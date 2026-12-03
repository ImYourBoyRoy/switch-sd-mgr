// ./src-tauri/src/core/cardapply.rs
//! Applying a delta to a real card: the high-level flow behind `delta-apply`, `delta-undo` and the
//! hidden `elevated-apply`.
//! Operational Notes: two processes cooperate. The UNPRIVILEGED side loads the delta, finds the card,
//! runs the pure gates (`platform::select_card_target`) and a read-only check of the card, shows the
//! plan, takes the person's confirmation, and then re-runs THIS BINARY with administrator rights
//! through the operating system's own prompt (`platform::elevate`), passing only paths, the card label
//! and a confirmation flag, never a password. The ELEVATED side trusts none of it: it enumerates the
//! disks again, re-runs every gate, opens the emuMMC partition exclusively, applies the delta with the
//! checks of `core::deltaapply`, and reports through a result file that only the invoking user can have
//! created. When the process already has administrator rights the same function runs in place. On
//! Linux, once `helper-install` has put a root-owned copy of this program in place, the passwordless
//! sudo route runs THAT copy (`platform::helper`); without it the operating system prompt is used.
//! The elevated side forbids the built-in main card label whatever the caller passes as `--main-label`
//! and exits with codes that never collide with sudo's own (see `EXIT_REFUSED`).
use super::deltaapply::{
    ApplyOptions, ApplyProgress, ApplyReport, DeviceReader, DeviceWriter, apply_delta, load_delta,
};
use super::overlay::DeltaManifest;
use crate::platform::{
    self, CardSelector, CardTarget, DiskInfo, GateCode, GateError, MAIN_CARD_LABEL,
};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

type Result<T> = std::result::Result<T, GateError>;

/// How the card is named on the command line: by label, never by a remembered device letter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardArg(pub String);

impl CardArg {
    fn selector(&self) -> CardSelector<'_> {
        // A whole-disk path is also accepted (the gates still demand the delta's label on that disk).
        if self.0.starts_with("/dev/")
            || self
                .0
                .to_ascii_lowercase()
                .starts_with(r"\\.\physicaldrive")
        {
            CardSelector::Disk(&self.0)
        } else {
            CardSelector::Label(&self.0)
        }
    }
}

/// Everything the elevated side needs; the same struct is built on the unprivileged side.
#[derive(Debug, Clone)]
pub struct ApplyRequest {
    pub delta: PathBuf,
    pub card: CardArg,
    pub undo_out: Option<PathBuf>,
    pub dry_run: bool,
    pub main_label: String,
    /// Unix uid to create files for when running as root (see `platform::elevate::invoker_uid`).
    pub invoker_uid: Option<u32>,
}

/// What a person is asked to confirm.
#[derive(Debug, Clone, Serialize)]
pub struct CardWritePlan {
    pub disk: String,
    pub model: Option<String>,
    pub card_size_bytes: u64,
    pub emummc_window: [u64; 2],
    pub description: String,
    pub kind: String,
    pub ranges: usize,
    pub bytes: u64,
    pub undo_file: Option<String>,
}

fn summarize(manifest: &DeltaManifest, target: &CardTarget, undo: Option<&Path>) -> CardWritePlan {
    CardWritePlan {
        disk: target.disk.path.clone(),
        model: target.disk.model.clone(),
        card_size_bytes: target.disk.size_bytes,
        emummc_window: [target.window.0, target.window.1],
        description: manifest.description.clone(),
        kind: manifest.kind.clone(),
        ranges: manifest.ranges.len(),
        bytes: manifest.ranges.iter().map(|r| r.length).sum(),
        undo_file: undo.map(|p| p.display().to_string()),
    }
}

/// The system the gates and the apply run against; replaced by a fake in tests.
pub struct Deps<'a> {
    pub disks: &'a dyn Fn() -> io::Result<Vec<DiskInfo>>,
    pub open_reader: &'a dyn Fn(&CardTarget) -> io::Result<Box<dyn DeviceReader>>,
    pub open_writer: &'a dyn Fn(&CardTarget) -> io::Result<Box<dyn DeviceWriter>>,
    /// Re-checks right before the write that nothing mounted the emuMMC window since enumeration.
    pub recheck: &'a dyn Fn(&CardTarget) -> Result<()>,
}

/// The live system.
pub fn real_deps() -> Deps<'static> {
    Deps {
        disks: &platform::enumerate_disks,
        open_reader: &|t| platform::rawio::open_reader(Path::new(&t.disk.path)),
        open_writer: &platform::open_card_writer,
        recheck: &platform::recheck_not_in_use,
    }
}

fn find_target(
    req: &ApplyRequest,
    manifest: &DeltaManifest,
    deps: &Deps<'_>,
) -> Result<CardTarget> {
    let disks = (deps.disks)().map_err(|e| {
        GateError::new(GateCode::Io, format!("cannot list the attached disks: {e}"))
    })?;
    // The built-in main card label is always forbidden, whatever the caller says: the caller of the
    // elevated entry point is not trusted to name the card that must never be written. A label the caller
    // adds (a main card with another name) is forbidden as well.
    let mut mains = vec![MAIN_CARD_LABEL];
    if !super::guard::is_main_label(&req.main_label, MAIN_CARD_LABEL) {
        mains.push(&req.main_label);
    }
    let mut chosen = None;
    for main in mains {
        chosen = Some(platform::select_card_target(
            &disks,
            req.card.selector(),
            manifest.target.label.as_deref(),
            main,
        )?);
    }
    chosen.ok_or_else(|| GateError::new(GateCode::NoSuchCard, "no card was selected"))
}

/// Read-only pre-flight: load the delta, find the card, run the pure gates. Returns the plan to confirm.
pub fn preflight(
    req: &ApplyRequest,
    deps: &Deps<'_>,
) -> Result<(DeltaManifest, CardTarget, CardWritePlan)> {
    let (manifest, _) = load_delta(&req.delta)?;
    let target = find_target(req, &manifest, deps)?;
    let plan = summarize(&manifest, &target, req.undo_out.as_deref());
    Ok((manifest, target, plan))
}

/// The privileged half (also the in-place path when already privileged): every gate again from
/// scratch, then the apply. `progress` and `cancel` are for a GUI in the same process.
pub fn apply_privileged(
    req: &ApplyRequest,
    deps: &Deps<'_>,
    mut progress: Option<&mut dyn FnMut(&ApplyProgress)>,
    cancel: Option<&AtomicBool>,
) -> Result<ApplyReport> {
    // A file-based emuMMC is written by `core::filebased` as the person, never by this elevated step.
    if let Ok((manifest, _)) = load_delta(&req.delta)
        && super::filebased::is_file_based(&manifest)
    {
        return Err(GateError::new(
            GateCode::LayoutMismatch,
            "this change is for an emuMMC kept as files on the card: it is written without administrator rights by the normal apply, not by the elevated step",
        ));
    }
    let (_manifest, target, _) = preflight(req, deps)?;
    (deps.recheck)(&target)?;
    let reader = |_: ()| (deps.open_reader)(&target);
    let writer = |_: ()| (deps.open_writer)(&target);
    let mut options = ApplyOptions::new(target.window);
    options.dry_run = req.dry_run;
    options.undo_out = req.undo_out.as_deref();
    if let Some(p) = progress.as_mut() {
        options.progress = Some(&mut **p);
    }
    options.cancel = cancel;
    #[cfg(unix)]
    let uid = req.invoker_uid;
    #[cfg(unix)]
    let creator = move |p: &Path| platform::elevate::create_file_as(p, uid);
    #[cfg(unix)]
    {
        options.create_file = Some(&creator);
    }
    apply_delta(&req.delta, &|| reader(()), &|| writer(()), options)
}

// ---------------------------------------------------------------------------------------------
// The result file (how the elevated process reports back)

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElevatedResult {
    Ok(ApplyReportWire),
    Error { code: GateCode, message: String },
}

/// `ApplyReport` as it travels through the result file.
pub type ApplyReportWire = serde_json::Value;

/// Writes the outcome to the pre-created result file. Unix, as root: the file must be a regular file
/// owned by the invoking user, never a symlink, so an elevated process cannot be steered into
/// overwriting something else.
pub fn write_result(
    path: &Path,
    uid: Option<u32>,
    outcome: &Result<ApplyReport>,
) -> io::Result<()> {
    let result = match outcome {
        Ok(report) => ElevatedResult::Ok(serde_json::to_value(report).unwrap_or_default()),
        Err(e) => ElevatedResult::Error {
            code: e.code,
            message: e.message.clone(),
        },
    };
    let json = serde_json::to_vec(&result).map_err(io::Error::other)?;
    // Open WITHOUT truncating: the checks below decide whether this file may be touched at all, and a
    // file that fails them must keep its contents (the path comes from an unprivileged caller).
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK,
    );
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata()?;
        // SAFETY: geteuid cannot fail.
        let root = unsafe { libc::geteuid() } == 0;
        if !meta.is_file() || (root && uid.is_some_and(|u| meta.uid() != u)) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the result file is not a regular file owned by the invoking user",
            ));
        }
    }
    file.set_len(0)?;
    io::Write::write_all(&mut file, &json)?;
    file.sync_all()
}

/// Reads and parses the result file after the elevated process finished.
pub fn read_result(path: &Path) -> Result<ApplyReport> {
    let text = std::fs::read(path).map_err(|e| {
        GateError::new(
            GateCode::Io,
            format!("the elevated step left no result: {e}"),
        )
    })?;
    let result: ElevatedResult = serde_json::from_slice(&text)
        .map_err(|_| GateError::new(GateCode::Io, "the elevated step did not report a result"))?;
    match result {
        ElevatedResult::Ok(value) => serde_json::from_value(value)
            .map_err(|e| GateError::new(GateCode::Io, format!("unreadable result: {e}"))),
        ElevatedResult::Error { code, message } => Err(GateError::new(code, message)),
    }
}

// ---------------------------------------------------------------------------------------------
// The unprivileged entry point

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// `~/switch-sd-backups/deltas/undo-<stamp>-<delta file name>`.
pub fn default_undo_path(delta: &Path) -> Option<PathBuf> {
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let name = delta.file_name()?.to_string_lossy().to_string();
    Some(
        home_dir()?
            .join("switch-sd-backups")
            .join("deltas")
            .join(format!("undo-{stamp}-{name}")),
    )
}

/// Tries to run the apply in place when the process can already read the card (dry runs, and writes
/// when already privileged); `Err(NeedsAdministrator)` tells the caller to elevate.
pub fn apply_in_place(req: &ApplyRequest, deps: &Deps<'_>) -> Result<ApplyReport> {
    apply_privileged(req, deps, None, None)
}

/// Exit codes of the hidden `elevated-apply` command. They avoid 1, which `sudo` itself uses when it
/// needs a password or does not allow the command, so the caller can tell "sudo said no" (try the next
/// way of asking) from "the elevated step ran and refused" (stop: asking again cannot help).
pub const EXIT_OK: i32 = 0;
pub const EXIT_REFUSED: i32 = 10;
pub const EXIT_NO_RESULT: i32 = 11;

/// The hidden `elevated-apply` command body: everything it needs is in `req`; it reports through
/// `result_file` and returns the exit code. It trusts nothing in `req`: `apply_privileged` re-runs every
/// gate from the disks as they are now.
pub fn elevated_main(req: &ApplyRequest, result_file: Option<&Path>) -> i32 {
    let outcome = apply_privileged(req, &real_deps(), None, None);
    let code = match &outcome {
        Ok(report) => {
            println!("{}", serde_json::to_string(report).unwrap_or_default());
            EXIT_OK
        }
        Err(error) => {
            eprintln!("REFUSED: {}", error.message);
            EXIT_REFUSED
        }
    };
    if let Some(path) = result_file
        && let Err(e) = write_result(path, req.invoker_uid, &outcome)
    {
        eprintln!("could not write the result file: {e}");
        return EXIT_NO_RESULT;
    }
    code
}

/// Builds the invocation that re-runs this binary elevated.
pub fn elevated_invocation(
    req: &ApplyRequest,
    result_file: &Path,
) -> io::Result<platform::elevate::Invocation> {
    let exe = std::env::current_exe()?;
    let mut args: Vec<String> = vec![
        "elevated-apply".into(),
        "--delta".into(),
        req.delta.display().to_string(),
        "--card".into(),
        req.card.0.clone(),
        "--main-label".into(),
        req.main_label.clone(),
        "--result-file".into(),
        result_file.display().to_string(),
    ];
    if let Some(undo) = &req.undo_out {
        args.extend(["--undo-out".into(), undo.display().to_string()]);
    }
    if req.dry_run {
        args.push("--dry-run".into());
    } else {
        args.push("--confirmed".into());
    }
    #[cfg(unix)]
    {
        // SAFETY: getuid cannot fail.
        args.extend([
            "--invoker-uid".into(),
            unsafe { libc::getuid() }.to_string(),
        ]);
    }
    Ok(platform::elevate::Invocation::new(exe, args))
}

/// Creates the owner-only result file the elevated process will fill.
pub fn create_result_file() -> io::Result<PathBuf> {
    let dir = std::env::temp_dir();
    for attempt in 0..100u32 {
        let name = format!(
            "ssm-apply-{}-{}-{attempt}.json",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        );
        let path = dir.join(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("could not create a result file"))
}

/// The full unprivileged flow: pre-flight, `confirm`, elevate, read the result. `confirm` is called
/// with the plan and returns whether to go ahead (the CLI asks for APPLY; the GUI shows its dialog).
pub fn delta_apply(
    req: &ApplyRequest,
    confirm: &mut dyn FnMut(&CardWritePlan) -> bool,
    forced_method: Option<&str>,
) -> Result<ApplyReport> {
    // An emuMMC kept as files on the card's memory-card partition is patched through the card's normal mount: no administrator rights, no helper.
    if let Ok((manifest, _)) = load_delta(&req.delta)
        && super::filebased::is_file_based(&manifest)
    {
        let deps = super::filebased::FileDeps {
            disks: &platform::enumerate_disks,
        };
        let (_manifest, _target, plan) = super::filebased::preflight(req, &deps)?;
        if !req.dry_run && !confirm(&plan) {
            return Err(GateError::new(GateCode::Cancelled, "cancelled by the user"));
        }
        return super::filebased::apply(req, &deps, None, None);
    }
    let deps = real_deps();
    let (_manifest, _target, plan) = preflight(req, &deps)?;
    // A real write that will go through the installed helper is refused up front when that helper is out
    // of date, before the person is asked to confirm anything.
    if !req.dry_run && !platform::elevate::is_privileged() {
        refuse_outdated_helper(&installed_helper_check())?;
    }
    // Dry runs and already-privileged runs need no prompt: try in place first.
    if req.dry_run || platform::elevate::is_privileged() {
        match apply_in_place(req, &deps) {
            Err(e)
                if e.code == GateCode::Io && req.dry_run && looks_like_permission(&e.message) => {}
            other => return other,
        }
    } else if !confirm(&plan) {
        return Err(GateError::new(GateCode::Cancelled, "cancelled by the user"));
    }
    if !req.dry_run && platform::elevate::is_privileged() {
        unreachable!("handled above");
    }
    let result_file = create_result_file()
        .map_err(|e| GateError::new(GateCode::Io, format!("cannot create the result file: {e}")))?;
    let inv = elevated_invocation(req, &result_file)
        .map_err(|e| GateError::new(GateCode::Io, e.to_string()))?;
    let helper = platform::helper::installed_copy();
    refuse_outdated_helper(&installed_helper_check())?;
    let ran = platform::elevate::run_elevated(&inv, forced_method, helper.as_deref());
    let outcome = match ran {
        Ok((_method, code)) => read_result(&result_file).map_err(|e| {
            if code != 0 && e.code == GateCode::Io {
                GateError::new(
                    GateCode::Io,
                    format!(
                        "the administrator step ended with code {code} and left no result ({})",
                        e.message
                    ),
                )
            } else {
                e
            }
        }),
        Err(e) => Err(GateError::new(GateCode::NeedsAdministrator, e.to_string())),
    };
    let _ = std::fs::remove_file(&result_file);
    outcome
}

/// The first words of the refusal for an installed helper that is out of date (the front end recognises them).
pub const HELPER_OUTDATED_PREFIX: &str = "The card helper needs a one-time refresh";

/// Whether the installed passwordless helper (Linux) may be handed the write: `Ok` when none is installed
/// (the operating system's own prompt is used) or the installed copy's protocol is current; the plain
/// reason otherwise. The helper is asked what it supports; a build or a changed file never matters.
fn installed_helper_check() -> std::result::Result<(), String> {
    if platform::helper::installed_copy().is_none() {
        return Ok(());
    }
    platform::helper::gate(
        &platform::helper::Paths::system(),
        &platform::helper::RealSystem,
    )
}

/// Turns the helper check into the refusal of a write: nothing was asked of the helper, nothing was written.
fn refuse_outdated_helper(check: &std::result::Result<(), String>) -> Result<()> {
    check.clone().map_err(|why| {
        GateError::new(
            GateCode::HelperOutdated,
            format!(
                "{HELPER_OUTDATED_PREFIX}: {why}. It will not be asked to write to the card until it is installed again"
            ),
        )
    })
}

fn looks_like_permission(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    m.contains("permission denied")
        || m.contains("access is denied")
        || m.contains("operation not permitted")
}

/// Convenience for callers that only have a label and a delta path.
pub fn request(
    delta: &Path,
    label: &str,
    undo_out: Option<PathBuf>,
    dry_run: bool,
) -> ApplyRequest {
    ApplyRequest {
        delta: delta.to_path_buf(),
        card: CardArg(label.to_string()),
        undo_out,
        dry_run,
        main_label: MAIN_CARD_LABEL.to_string(),
        invoker_uid: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::deltaapply::FileDevice;
    use crate::core::overlay::{DeltaManifest, DeltaRange, DeltaTarget, write_header};
    use crate::platform::{PartInfo, SECTOR};
    use sha2::{Digest, Sha256};
    use std::fs::File;
    use std::io::Write;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn sha(b: &[u8]) -> String {
        hex(&Sha256::digest(b))
    }

    /// A card image: MBR with a FAT partition and an emuMMC partition of 16 pages at 64 KiB.
    const EMUMMC_START: u64 = 64 * 1024;
    const EMUMMC_LEN: u64 = 16 * 4096;

    fn card_image() -> Vec<u8> {
        let mut image = vec![0u8; (EMUMMC_START + EMUMMC_LEN + 4096) as usize];
        let mut x = 12345u64;
        for b in image.iter_mut() {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *b = (x >> 33) as u8;
        }
        image[..512].fill(0);
        image[0x1b8..0x1bc].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
        let set = |image: &mut [u8], i: usize, kind: u8, start: u64, len: u64| {
            let e = 0x1be + i * 16;
            image[e + 4] = kind;
            image[e + 8..e + 12].copy_from_slice(&((start / SECTOR) as u32).to_le_bytes());
            image[e + 12..e + 16].copy_from_slice(&((len / SECTOR) as u32).to_le_bytes());
        };
        set(&mut image, 0, 0x0c, 4096, 60 * 1024);
        set(&mut image, 1, 0xe0, EMUMMC_START, EMUMMC_LEN);
        image[510] = 0x55;
        image[511] = 0xaa;
        image
    }

    fn write_delta(path: &Path, base: &[u8], label: Option<&str>) -> Vec<u8> {
        let offset = (EMUMMC_START + 2 * 4096) as usize;
        let new: Vec<u8> = (0..4096).map(|i| (i % 251) as u8 ^ 0x5a).collect();
        let manifest = DeltaManifest {
            format: 1,
            kind: "install".into(),
            created: 1,
            tool: "test".into(),
            description: "test install".into(),
            target: DeltaTarget {
                label: label.map(str::to_string),
                source: "block_device".into(),
                device_size: base.len() as u64,
                mbr_signature: hex(&base[0x1b8..0x1bc]),
                first_sector_sha256: sha(&base[..512]),
                base_offset: EMUMMC_START,
                layout: None,
            },
            window: [EMUMMC_START, EMUMMC_START + EMUMMC_LEN],
            partitions: vec![],
            ranges: vec![DeltaRange {
                offset: offset as u64,
                length: 4096,
                data_offset: 0,
                old_sha256: sha(&base[offset..offset + 4096]),
                new_sha256: sha(&new),
            }],
            total_bytes: 4096,
        };
        let mut f = File::create(path).unwrap();
        write_header(&mut f, &manifest).unwrap();
        f.write_all(&new).unwrap();
        let mut expected = base.to_vec();
        expected[offset..offset + 4096].copy_from_slice(&new);
        expected
    }

    fn disks(label: &str, usb: bool, mounted: bool, image_len: u64) -> Vec<DiskInfo> {
        vec![DiskInfo {
            path: "/dev/fake".into(),
            size_bytes: image_len,
            model: Some("Fake Reader".into()),
            usb,
            removable: usb,
            partitions: vec![
                PartInfo {
                    path: "/dev/fake1".into(),
                    index: 1,
                    label: Some(label.into()),
                    fstype: Some("vfat".into()),
                    start_bytes: 4096,
                    size_bytes: 60 * 1024,
                    mbr_type: Some(0x0c),
                    mounted_at: vec![],
                },
                PartInfo {
                    path: "/dev/fake2".into(),
                    index: 2,
                    label: None,
                    fstype: None,
                    start_bytes: EMUMMC_START,
                    size_bytes: EMUMMC_LEN,
                    mbr_type: Some(0xe0),
                    mounted_at: if mounted {
                        vec!["/mnt/x".into()]
                    } else {
                        vec![]
                    },
                },
            ],
        }]
    }

    struct Scenario {
        dir: PathBuf,
        image: PathBuf,
    }

    fn scenario(name: &str, delta_label: Option<&str>) -> (Scenario, Vec<u8>, Vec<u8>) {
        let dir = std::env::temp_dir().join(format!("ssm-cardapply-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let base = card_image();
        std::fs::write(dir.join("card.img"), &base).unwrap();
        let expected = write_delta(&dir.join("x.delta"), &base, delta_label);
        (
            Scenario {
                image: dir.join("card.img"),
                dir,
            },
            base,
            expected,
        )
    }

    fn run(
        s: &Scenario,
        disk_list: Vec<DiskInfo>,
        card: &str,
        dry_run: bool,
        undo: &str,
    ) -> Result<ApplyReport> {
        let image = s.image.clone();
        let image2 = s.image.clone();
        let disks_fn = move || Ok(disk_list.clone());
        let reader = move |_: &CardTarget| -> io::Result<Box<dyn DeviceReader>> {
            // The fake "block device" is a regular file that claims to be one.
            let file = File::open(&image)?;
            Ok(Box::new(FileDevice::from_file(file, true)))
        };
        let writer = move |t: &CardTarget| -> io::Result<Box<dyn DeviceWriter>> {
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&image2)?;
            Ok(Box::new(platform::rawio::PartitionWriter::new(
                file,
                0,
                t.disk.size_bytes,
            )))
        };
        let deps = Deps {
            disks: &disks_fn,
            open_reader: &reader,
            open_writer: &writer,
            recheck: &|_| Ok(()),
        };
        let mut req = request(
            &s.dir.join("x.delta"),
            card,
            Some(s.dir.join(undo)),
            dry_run,
        );
        req.main_label = MAIN_CARD_LABEL.to_string();
        apply_privileged(&req, &deps, None, None)
    }

    #[test]
    fn a_full_apply_runs_every_gate_writes_inside_the_window_and_the_undo_file_restores_the_card() {
        let (s, base, expected) = scenario("full", Some("SWITCHTEST"));
        let len = base.len() as u64;
        let report = run(
            &s,
            disks("SWITCHTEST", true, false, len),
            "SWITCHTEST",
            false,
            "undo1",
        )
        .unwrap();
        assert_eq!(report.status, crate::core::deltaapply::ApplyStatus::Applied);
        assert!(report.verified);
        assert_eq!(std::fs::read(&s.image).unwrap(), expected);
        // Undo: the undo file is itself a delta for the same card and restores it byte for byte.
        let image = s.image.clone();
        let _ = image;
        let mut req = request(
            &s.dir.join("undo1"),
            "SWITCHTEST",
            Some(s.dir.join("undo2")),
            false,
        );
        req.main_label = MAIN_CARD_LABEL.to_string();
        let list = disks("SWITCHTEST", true, false, len);
        let disks_fn = move || Ok(list.clone());
        let p1 = s.image.clone();
        let p2 = s.image.clone();
        let reader = move |_: &CardTarget| -> io::Result<Box<dyn DeviceReader>> {
            Ok(Box::new(FileDevice::from_file(File::open(&p1)?, true)))
        };
        let writer = move |t: &CardTarget| -> io::Result<Box<dyn DeviceWriter>> {
            let f = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&p2)?;
            Ok(Box::new(platform::rawio::PartitionWriter::new(
                f,
                0,
                t.disk.size_bytes,
            )))
        };
        let deps = Deps {
            disks: &disks_fn,
            open_reader: &reader,
            open_writer: &writer,
            recheck: &|_| Ok(()),
        };
        apply_privileged(&req, &deps, None, None).unwrap();
        assert_eq!(std::fs::read(&s.image).unwrap(), base);
    }

    #[test]
    fn every_card_gate_refuses_before_anything_is_written() {
        let (s, base, _) = scenario("gates", Some("SWITCHTEST"));
        let len = base.len() as u64;
        let code = |r: Result<ApplyReport>| r.unwrap_err().code;
        // Not a USB disk.
        assert_eq!(
            code(run(
                &s,
                disks("SWITCHTEST", false, false, len),
                "SWITCHTEST",
                false,
                "u1"
            )),
            GateCode::NotUsb
        );
        // The emuMMC partition is mounted.
        assert_eq!(
            code(run(
                &s,
                disks("SWITCHTEST", true, true, len),
                "SWITCHTEST",
                false,
                "u2"
            )),
            GateCode::Mounted
        );
        // Another card carries the requested label but the delta was built for SWITCHTEST.
        assert_eq!(
            code(run(
                &s,
                disks("OTHER", true, false, len),
                "OTHER",
                false,
                "u3"
            )),
            GateCode::LabelNotOnDisk
        );
        // The card is a different size than the delta's target (the device itself grew by a page).
        let mut bigger = base.clone();
        bigger.extend(vec![0u8; 4096]);
        std::fs::write(&s.image, &bigger).unwrap();
        assert_eq!(
            code(run(
                &s,
                disks("SWITCHTEST", true, false, len + 4096),
                "SWITCHTEST",
                false,
                "u4"
            )),
            GateCode::SizeMismatch
        );
        assert_eq!(
            std::fs::read(&s.image).unwrap(),
            bigger,
            "refusals never write"
        );
        for n in ["u1", "u2", "u3", "u4"] {
            assert!(!s.dir.join(n).exists(), "no undo file for a refused apply");
        }
    }

    #[test]
    fn the_main_card_label_and_a_label_less_delta_are_refused() {
        let _lock = crate::core::guard::lock_on_for_test();
        let (s, base, _) = scenario("main", Some("SWITCH SD"));
        let len = base.len() as u64;
        let e = run(
            &s,
            disks("SWITCH SD", true, false, len),
            "SWITCH SD",
            false,
            "u1",
        )
        .unwrap_err();
        assert_eq!(e.code, GateCode::DeltaTargetsMainCard);
        let (s2, base2, _) = scenario("nolabel", None);
        let e = run(
            &s2,
            disks("SWITCHTEST", true, false, base2.len() as u64),
            "SWITCHTEST",
            false,
            "u1",
        )
        .unwrap_err();
        assert_eq!(e.code, GateCode::DeltaHasNoLabel);
        // The delta is for SWITCHTEST but the disk also carries the main card's label.
        let (s3, base3, _) = scenario("both", Some("SWITCHTEST"));
        let mut both = disks("SWITCHTEST", true, false, base3.len() as u64);
        both[0].partitions[0].label = Some("SWITCHTEST".into());
        both[0].partitions.push(PartInfo {
            path: "/dev/fake3".into(),
            index: 3,
            label: Some("SWITCH SD".into()),
            fstype: Some("vfat".into()),
            start_bytes: 0,
            size_bytes: 4096,
            mbr_type: Some(0x0c),
            mounted_at: vec![],
        });
        let e = run(&s3, both, "SWITCHTEST", false, "u1").unwrap_err();
        assert_eq!(e.code, GateCode::HoldsMainCard);
    }

    #[test]
    fn a_repartitioned_card_is_refused_by_the_partition_table_gate() {
        let (s, base, _) = scenario("mbr", Some("SWITCHTEST"));
        let len = base.len() as u64;
        // The OS view says the emuMMC window is where the delta expects it, but the bytes on the card
        // no longer carry an emuMMC entry there (and the first sector hash differs): refused.
        let mut changed = base.clone();
        changed[0x1be + 16 + 4] = 0x83;
        std::fs::write(&s.image, &changed).unwrap();
        let e = run(
            &s,
            disks("SWITCHTEST", true, false, len),
            "SWITCHTEST",
            false,
            "u1",
        )
        .unwrap_err();
        assert_eq!(e.code, GateCode::FirstSectorMismatch);
        assert_eq!(std::fs::read(&s.image).unwrap(), changed);
    }

    #[test]
    fn a_dry_run_passes_the_gates_and_reports_what_would_be_written() {
        let (s, base, _) = scenario("dry", Some("SWITCHTEST"));
        let report = run(
            &s,
            disks("SWITCHTEST", true, false, base.len() as u64),
            "SWITCHTEST",
            true,
            "u",
        )
        .unwrap();
        assert_eq!(report.status, crate::core::deltaapply::ApplyStatus::DryRun);
        assert_eq!(report.ranges, 1);
        assert_eq!(report.window, [EMUMMC_START, EMUMMC_START + EMUMMC_LEN]);
        assert_eq!(std::fs::read(&s.image).unwrap(), base);
        assert!(!s.dir.join("u").exists());
    }

    #[test]
    fn the_caller_cannot_weaken_the_main_card_gate_by_naming_another_main_label() {
        let _lock = crate::core::guard::lock_on_for_test();
        let (s, base, _) = scenario("weaken", Some("SWITCHTEST"));
        let mut both = disks("SWITCHTEST", true, false, base.len() as u64);
        both[0].partitions.push(PartInfo {
            path: "/dev/fake3".into(),
            index: 3,
            label: Some("SWITCH SD".into()),
            fstype: Some("vfat".into()),
            start_bytes: 0,
            size_bytes: 4096,
            mbr_type: Some(0x0c),
            mounted_at: vec![],
        });
        let list = both.clone();
        let disks_fn = move || Ok(list.clone());
        let reader = |_: &CardTarget| -> io::Result<Box<dyn DeviceReader>> {
            Err(io::Error::other("must not be reached"))
        };
        let writer = |_: &CardTarget| -> io::Result<Box<dyn DeviceWriter>> {
            Err(io::Error::other("must not be reached"))
        };
        let deps = Deps {
            disks: &disks_fn,
            open_reader: &reader,
            open_writer: &writer,
            recheck: &|_| Ok(()),
        };
        // The caller says the main card is called "SOMETHING ELSE": the built-in label still applies.
        let mut req = request(
            &s.dir.join("x.delta"),
            "SWITCHTEST",
            Some(s.dir.join("u")),
            false,
        );
        req.main_label = "SOMETHING ELSE".into();
        let e = apply_privileged(&req, &deps, None, None).unwrap_err();
        assert_eq!(e.code, GateCode::HoldsMainCard);
        // And a label the caller adds is forbidden too.
        let mut other = both;
        other[0].partitions[2].label = Some("MY MAIN".into());
        let list = other.clone();
        let disks_fn = move || Ok(list.clone());
        let deps = Deps {
            disks: &disks_fn,
            open_reader: &reader,
            open_writer: &writer,
            recheck: &|_| Ok(()),
        };
        req.main_label = "my main".into();
        let e = apply_privileged(&req, &deps, None, None).unwrap_err();
        assert_eq!(e.code, GateCode::HoldsMainCard);
    }

    #[test]
    fn the_elevated_exit_codes_never_collide_with_the_one_sudo_uses_for_a_refusal() {
        assert_eq!(EXIT_OK, 0);
        assert_ne!(EXIT_REFUSED, 1);
        assert_ne!(EXIT_NO_RESULT, 1);
        assert_ne!(EXIT_REFUSED, EXIT_NO_RESULT);
        for reserved in [126, 127] {
            assert_ne!(EXIT_REFUSED, reserved);
            assert_ne!(EXIT_NO_RESULT, reserved);
        }
    }

    #[test]
    fn an_out_of_date_helper_is_refused_before_it_is_asked_to_write_and_a_current_one_is_not() {
        assert!(refuse_outdated_helper(&Ok(())).is_ok());
        let refused = refuse_outdated_helper(&Err("it speaks protocol 0".to_string())).unwrap_err();
        assert_eq!(refused.code, GateCode::HelperOutdated);
        assert!(refused.message.starts_with(HELPER_OUTDATED_PREFIX));
        assert!(
            refused.message.contains("protocol 0"),
            "{}",
            refused.message
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_result_path_that_is_a_link_leaves_the_file_behind_it_untouched() {
        let dir = std::env::temp_dir().join(format!("ssm-result-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let precious = dir.join("precious");
        std::fs::write(&precious, "do not lose me").unwrap();
        std::os::unix::fs::symlink(&precious, dir.join("link")).unwrap();
        let failure: Result<ApplyReport> = Err(GateError::new(GateCode::Mounted, "mounted"));
        assert!(write_result(&dir.join("link"), None, &failure).is_err());
        assert_eq!(
            std::fs::read_to_string(&precious).unwrap(),
            "do not lose me"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_result_file_round_trips_and_is_only_written_through_a_pre_created_regular_file() {
        let dir = std::env::temp_dir().join(format!("ssm-result-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = create_result_file().unwrap();
        let failure: Result<ApplyReport> = Err(GateError::new(GateCode::Mounted, "mounted"));
        write_result(&path, None, &failure).unwrap();
        let back = read_result(&path).unwrap_err();
        assert_eq!(back.code, GateCode::Mounted);
        assert_eq!(back.message, "mounted");
        // A path that does not exist is not created (only a pre-created file is written).
        assert!(write_result(&dir.join("absent.json"), None, &failure).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&path, dir.join("link.json")).unwrap();
            assert!(
                write_result(&dir.join("link.json"), None, &failure).is_err(),
                "never follows a symlink"
            );
        }
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_elevated_invocation_carries_paths_and_a_confirmation_but_never_a_password() {
        let mut req = request(
            Path::new("/tmp/x.delta"),
            "MY CARD",
            Some(PathBuf::from("/tmp/undo")),
            false,
        );
        req.main_label = "SWITCH SD".into();
        let inv = elevated_invocation(&req, Path::new("/tmp/result.json")).unwrap();
        assert_eq!(inv.args[0], "elevated-apply");
        assert!(inv.args.contains(&"--confirmed".to_string()));
        assert!(inv.args.contains(&"MY CARD".to_string()));
        assert!(!inv.args.iter().any(|a| a.to_lowercase().contains("pass")));
        req.dry_run = true;
        let dry = elevated_invocation(&req, Path::new("/tmp/result.json")).unwrap();
        assert!(dry.args.contains(&"--dry-run".to_string()));
        assert!(!dry.args.contains(&"--confirmed".to_string()));
    }
}
