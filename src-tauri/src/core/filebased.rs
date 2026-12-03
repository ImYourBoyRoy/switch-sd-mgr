// ./src-tauri/src/core/filebased.rs
//! Applying a delta to an emuMMC that is kept as files on the card's FAT partition (Hekate's file-based emuMMC).
//! Operational Notes: the partition-based card writer (`cardapply`) opens a raw partition with administrator rights. A file-based emuMMC needs none of
//! that: its BOOT0, BOOT1 and numbered part files are pre-allocated files on the card's normal mount, so a same-size overwrite of their bytes never
//! changes the card's file allocation, and the person's own account can write them. Everything else is the same discipline as the partition writer, and
//! the same code runs it (`deltaapply::apply_delta`): every gate before the first byte, the delta's own data hashed, the card's identity (size, first
//! sector) checked, every range holding exactly the old bytes, an undo file written and re-parsed first, then the write, a flush, and a read-back through a
//! fresh reader. What is different, and checked here before that code runs:
//! * the delta must carry the card's label, never the main card's (the built-in label and the caller's; a lifted testing lock is `core::guard`'s switch);
//! * the card must be attached over USB, must not also carry the main card's label, and its memory-card partition must be mounted;
//! * the emuMMC the card keeps NOW must be a file-based one whose part files are exactly the ones the delta was built for (the same BOOT0, BOOT1 and parts,
//!   the same length of each): a delta for one set is never applied to another;
//! * a write can only land inside the files (`NandStore::write_at` refuses anything past a file's end, so nothing can grow or shrink).
//!
//! Nothing here types or reads a password and nothing here is elevated; `elevated-apply` never reaches this module and refuses a file-based delta.
use super::cardapply::{ApplyRequest, CardWritePlan};
use super::deltaapply::{
    ApplyOptions, ApplyProgress, ApplyReport, DeviceReader, DeviceWriter, apply_delta, load_delta,
};
use super::guard;
use super::nandstore::{self, Discovery, NandKind, SplitFiles, SplitLayout, StoreDevice};
use super::overlay::{DeltaLayout, DeltaManifest};
use crate::platform::{DiskInfo, GateCode, GateError, MAIN_CARD_LABEL, PartInfo};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

type Result<T> = std::result::Result<T, GateError>;

/// A delta built for a file-based emuMMC.
pub fn is_file_based(manifest: &DeltaManifest) -> bool {
    manifest.target.source == "split_files" || manifest.target.layout.is_some()
}

/// What the gates found: the card, its memory-card partition and the proven part files.
#[derive(Debug, Clone)]
pub struct FileTarget {
    pub disk: DiskInfo,
    pub partition: PartInfo,
    pub layout: SplitLayout,
}

impl FileTarget {
    /// The writable bytes: the logical storage (BOOT0, BOOT1, the GPP).
    pub fn window(&self) -> (u64, u64) {
        (0, self.layout.len())
    }
}

fn gate(code: GateCode, message: impl Into<String>) -> GateError {
    GateError::new(code, message)
}

fn same_layout(have: &SplitLayout, wanted: &DeltaLayout) -> bool {
    wanted.kind == "split_files"
        && wanted.segment == have.segment
        && wanted.file_sizes == have.sizes()
}

/// The card gates for a file-based emuMMC, in the order of the partition writer's (`platform::select_card_target`), then the layout gates.
/// Pure over the disk list and the card's files, so it is tested without a card.
pub fn select_file_target(
    disks: &[DiskInfo],
    selector: &str,
    manifest: &DeltaManifest,
    main_label: &str,
) -> Result<FileTarget> {
    let want = match manifest.target.label.as_deref() {
        None | Some("") => {
            return Err(gate(
                GateCode::DeltaHasNoLabel,
                "the delta does not name a card label (it was built for an image file)",
            ));
        }
        Some(label) => label,
    };
    // The built-in label is forbidden whatever the caller says; a label the caller adds is forbidden as well.
    for main in [MAIN_CARD_LABEL, main_label] {
        if guard::refuses_label(want, main) {
            return Err(gate(
                GateCode::DeltaTargetsMainCard,
                "the delta targets the main card's label",
            ));
        }
    }
    let by_disk = selector.starts_with("/dev/")
        || selector
            .to_ascii_lowercase()
            .starts_with(r"\\.\physicaldrive");
    let disk = disks
        .iter()
        .find(|d| {
            if by_disk {
                d.path == selector
            } else {
                d.has_label(selector)
            }
        })
        .ok_or_else(|| {
            gate(
                GateCode::NoSuchCard,
                format!("no attached disk has a partition labelled {selector}"),
            )
        })?;
    if !disk.usb {
        return Err(gate(
            GateCode::NotUsb,
            format!("{} is not a USB disk", disk.path),
        ));
    }
    if !disk.has_label(want) {
        return Err(gate(
            GateCode::LabelNotOnDisk,
            format!(
                "no partition labelled {want} on {} (the delta was built for that card)",
                disk.path
            ),
        ));
    }
    for main in [MAIN_CARD_LABEL, main_label] {
        if guard::refuses_write(disk.partitions.iter().any(|p| {
            p.label
                .as_deref()
                .is_some_and(|l| guard::is_main_label(l, main))
        })) {
            return Err(gate(
                GateCode::HoldsMainCard,
                format!("{} holds a partition labelled {main}", disk.path),
            ));
        }
    }
    let partition = disk
        .partitions
        .iter()
        .find(|p| p.label.as_deref() == Some(want))
        .expect("has_label was checked")
        .clone();
    let mount = partition.mounted_at.first().ok_or_else(|| {
        gate(
            GateCode::NotMounted,
            format!(
                "the card labelled {want} is not mounted, so its emuMMC files cannot be reached"
            ),
        )
    })?;
    let has_partition = disk.partitions.iter().any(PartInfo::is_emummc);
    let layout = match nandstore::discover(std::path::Path::new(mount), has_partition) {
        Discovery::Found(found) if found.kind == NandKind::SplitFiles => {
            found.split.expect("a file-based emuMMC carries its layout")
        }
        Discovery::Found(_) | Discovery::Absent => {
            return Err(gate(
                GateCode::LayoutMismatch,
                format!("the card labelled {want} does not keep its emuMMC as files now"),
            ));
        }
        Discovery::Broken(error) => {
            return Err(gate(
                GateCode::LayoutMismatch,
                format!("the emuMMC files on {want} cannot be used: {error}"),
            ));
        }
    };
    let built_for = manifest.target.layout.as_ref().ok_or_else(|| {
        gate(
            GateCode::LayoutMismatch,
            "the delta does not say which emuMMC files it was built for",
        )
    })?;
    if !same_layout(&layout, built_for) {
        return Err(gate(
            GateCode::LayoutMismatch,
            "the emuMMC files on the card are not the ones the delta was built for (a part was added, removed or changed size)",
        ));
    }
    let end = layout.len();
    if manifest.window[0] > manifest.window[1] || manifest.window[1] > end {
        return Err(gate(
            GateCode::OutsideWindow,
            "the delta's window lies outside the emuMMC files",
        ));
    }
    Ok(FileTarget {
        disk: disk.clone(),
        partition,
        layout,
    })
}

/// The plan a person confirms (the same shape the partition writer shows).
pub fn plan_of(
    manifest: &DeltaManifest,
    target: &FileTarget,
    undo: Option<&std::path::Path>,
) -> CardWritePlan {
    CardWritePlan {
        disk: target.disk.path.clone(),
        model: target.disk.model.clone(),
        card_size_bytes: target.disk.size_bytes,
        emummc_window: [manifest.window[0], manifest.window[1]],
        description: manifest.description.clone(),
        kind: manifest.kind.clone(),
        ranges: manifest.ranges.len(),
        bytes: manifest.ranges.iter().map(|r| r.length).sum(),
        undo_file: undo.map(|p| p.display().to_string()),
    }
}

/// Where a delta may be applied. A single seam so tests use a fake disk list.
pub struct FileDeps<'a> {
    pub disks: &'a dyn Fn() -> io::Result<Vec<DiskInfo>>,
}

/// Read-only: loads the delta, runs the card gates and returns the plan to confirm.
pub fn preflight(
    req: &ApplyRequest,
    deps: &FileDeps<'_>,
) -> Result<(DeltaManifest, FileTarget, CardWritePlan)> {
    let (manifest, _) = load_delta(&req.delta)?;
    let disks = (deps.disks)()
        .map_err(|e| gate(GateCode::Io, format!("cannot list the attached disks: {e}")))?;
    let target = select_file_target(&disks, &req.card.0, &manifest, &req.main_label)?;
    let plan = plan_of(&manifest, &target, req.undo_out.as_deref());
    Ok((manifest, target, plan))
}

/// The apply: every gate again from scratch, then `deltaapply::apply_delta` through readers and a writer over the part files.
pub fn apply(
    req: &ApplyRequest,
    deps: &FileDeps<'_>,
    progress: Option<&mut dyn FnMut(&ApplyProgress)>,
    cancel: Option<&AtomicBool>,
) -> Result<ApplyReport> {
    let (_manifest, target, _) = preflight(req, deps)?;
    run(
        &req.delta,
        &target.layout.folder,
        target.window(),
        req.undo_out.as_deref(),
        req.dry_run,
        req.invoker_uid,
        progress,
        cancel,
    )
}

/// Applies a delta to a COPY of a file-based emuMMC (a rehearsal or a test, by the path of one of its part files or its folder): the same code as
/// the card, without the card gates (a copy has no label and is no disk). It still refuses a copy that lies on the main card, a set that is not
/// the one the delta was built for, and anything that is not a file-based emuMMC. Never used for cards.
pub fn apply_to_set(
    delta: &Path,
    target: &Path,
    undo_out: Option<&Path>,
    dry_run: bool,
) -> Result<ApplyReport> {
    let (manifest, _) = load_delta(delta)?;
    if let Some(folder) = target.parent() {
        guard::refuse_folder_on_main_card(folder)
            .map_err(|e| gate(GateCode::DeltaTargetsMainCard, e.to_string()))?;
    }
    let layout = nandstore::split_layout_of(target)
        .map_err(|e| gate(GateCode::LayoutMismatch, e.message))?
        .ok_or_else(|| {
            gate(
                GateCode::NotBlockDevice,
                format!(
                    "{} is not part of an emuMMC kept as files",
                    target.display()
                ),
            )
        })?;
    let built_for = manifest.target.layout.as_ref().ok_or_else(|| {
        gate(
            GateCode::LayoutMismatch,
            "the delta does not say which emuMMC files it was built for",
        )
    })?;
    if !same_layout(&layout, built_for) {
        return Err(gate(
            GateCode::LayoutMismatch,
            "the emuMMC files are not the ones the delta was built for (a part was added, removed or changed size)",
        ));
    }
    let window = (0, layout.len());
    if manifest.window[0] > manifest.window[1] || manifest.window[1] > window.1 {
        return Err(gate(
            GateCode::OutsideWindow,
            "the delta's window lies outside the emuMMC files",
        ));
    }
    run(
        delta,
        &layout.folder,
        window,
        undo_out,
        dry_run,
        None,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn run(
    delta: &Path,
    folder: &Path,
    window: (u64, u64),
    undo_out: Option<&Path>,
    dry_run: bool,
    invoker_uid: Option<u32>,
    mut progress: Option<&mut dyn FnMut(&ApplyProgress)>,
    cancel: Option<&AtomicBool>,
) -> Result<ApplyReport> {
    let read_folder: PathBuf = folder.to_path_buf();
    let reader = move || -> io::Result<Box<dyn DeviceReader>> {
        Ok(Box::new(StoreDevice(Box::new(SplitFiles::open(
            SplitLayout::discover(&read_folder)?,
        )?))))
    };
    let write_folder: PathBuf = folder.to_path_buf();
    let writer = move || -> io::Result<Box<dyn DeviceWriter>> {
        Ok(Box::new(StoreDevice(Box::new(SplitFiles::open_write(
            SplitLayout::discover(&write_folder)?,
        )?))))
    };
    let mut options = ApplyOptions::new(window);
    // The logical storage of a file-based emuMMC is made of regular files and has no partition table of its own to check; its identity is its size,
    // its first sector and its part files (checked by the callers).
    options.allow_regular_file = true;
    options.require_mbr_window = false;
    options.dry_run = dry_run;
    options.undo_out = undo_out;
    if let Some(p) = progress.as_mut() {
        options.progress = Some(&mut **p);
    }
    options.cancel = cancel;
    #[cfg(unix)]
    let creator = move |p: &Path| crate::platform::elevate::create_file_as(p, invoker_uid);
    #[cfg(unix)]
    {
        options.create_file = Some(&creator);
    }
    #[cfg(not(unix))]
    let _ = invoker_uid;
    apply_delta(delta, &reader, &writer, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::deltaapply::ApplyStatus;
    use crate::core::overlay::{DeltaRange, DeltaTarget, describe_target, write_header};
    use sha2::{Digest, Sha256};
    use std::io::Write;

    const SEG: u64 = 1 << 20;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn sha(b: &[u8]) -> String {
        hex(&Sha256::digest(b))
    }

    fn pattern(len: u64, salt: u64) -> Vec<u8> {
        (0..len)
            .map(|i| ((i.wrapping_mul(2654435761).wrapping_add(salt)) >> 7) as u8)
            .collect()
    }

    /// A mounted card: a folder with a file-based emuMMC of BOOT0, BOOT1 and parts of `SEG`, `SEG` and `SEG / 2` bytes.
    fn card(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssm-filebased-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let emmc = dir.join("emuMMC/SD00/eMMC");
        std::fs::create_dir_all(&emmc).unwrap();
        std::fs::write(
            dir.join("emuMMC/emummc.ini"),
            "[emummc]\nenabled=1\nsector=0x0\npath=emuMMC/SD00\nnintendo_path=emuMMC/SD00/Nintendo\n",
        )
        .unwrap();
        std::fs::write(dir.join("emuMMC/SD00/file_based"), b"").unwrap();
        std::fs::write(emmc.join("BOOT0"), pattern(nandstore::BOOT_REGION_BYTES, 1)).unwrap();
        std::fs::write(emmc.join("BOOT1"), pattern(nandstore::BOOT_REGION_BYTES, 2)).unwrap();
        for (i, len) in [SEG, SEG, SEG / 2].iter().enumerate() {
            std::fs::write(emmc.join(format!("{i:02}")), pattern(*len, 10 + i as u64)).unwrap();
        }
        dir
    }

    fn emmc(dir: &Path) -> PathBuf {
        dir.join("emuMMC/SD00/eMMC")
    }

    /// Every byte of the logical storage, read through the plain files (the expected result of any write).
    fn flat(dir: &Path) -> Vec<u8> {
        let mut all = Vec::new();
        for name in ["BOOT0", "BOOT1", "00", "01", "02"] {
            all.extend(std::fs::read(emmc(dir).join(name)).unwrap());
        }
        all
    }

    fn disks(label: &str, dir: &Path, usb: bool, mounted: bool) -> Vec<DiskInfo> {
        vec![DiskInfo {
            path: "/dev/fake".into(),
            size_bytes: 256 << 30,
            model: Some("Fake Reader".into()),
            usb,
            removable: usb,
            partitions: vec![PartInfo {
                path: "/dev/fake1".into(),
                index: 1,
                label: Some(label.into()),
                fstype: Some("vfat".into()),
                start_bytes: 1 << 20,
                size_bytes: 255 << 30,
                mbr_type: Some(0x0c),
                mounted_at: if mounted {
                    vec![dir.display().to_string()]
                } else {
                    vec![]
                },
            }],
        }]
    }

    /// A delta that rewrites three stretches: inside BOOT1, across the 00 / 01 boundary and across 01 / 02. Returns the bytes the card must hold after.
    fn write_delta(path: &Path, dir: &Path, label: Option<&str>) -> Vec<u8> {
        let base = flat(dir);
        let target = describe_target(
            &emmc(dir).join("00"),
            label.map(str::to_string),
            nandstore::GPP_OFFSET,
        )
        .unwrap();
        let spots: [(u64, usize); 3] = [
            (nandstore::BOOT_REGION_BYTES + 4096, 4096),
            (nandstore::GPP_OFFSET + SEG - 8192, 16384),
            (nandstore::GPP_OFFSET + 2 * SEG - 4096, 8192),
        ];
        let mut expected = base.clone();
        let mut data = Vec::new();
        let mut ranges = Vec::new();
        for (offset, len) in spots {
            let new: Vec<u8> = (0..len).map(|i| (i % 253) as u8 ^ 0x5a).collect();
            ranges.push(DeltaRange {
                offset,
                length: len as u64,
                data_offset: data.len() as u64,
                old_sha256: sha(&base[offset as usize..offset as usize + len]),
                new_sha256: sha(&new),
            });
            expected[offset as usize..offset as usize + len].copy_from_slice(&new);
            data.extend(new);
        }
        let manifest = DeltaManifest {
            format: 1,
            kind: "install".into(),
            created: 1,
            tool: "test".into(),
            description: "test install".into(),
            target,
            window: [0, base.len() as u64],
            partitions: vec![],
            ranges,
            total_bytes: data.len() as u64,
        };
        let mut f = std::fs::File::create(path).unwrap();
        write_header(&mut f, &manifest).unwrap();
        f.write_all(&data).unwrap();
        expected
    }

    fn request(delta: &Path, label: &str, undo: &Path, dry: bool) -> ApplyRequest {
        let mut req = crate::core::cardapply::request(delta, label, Some(undo.to_path_buf()), dry);
        req.main_label = MAIN_CARD_LABEL.to_string();
        req
    }

    fn run(
        delta: &Path,
        list: Vec<DiskInfo>,
        label: &str,
        undo: &Path,
        dry: bool,
    ) -> Result<ApplyReport> {
        let disks_fn = move || Ok(list.clone());
        apply(
            &request(delta, label, undo, dry),
            &FileDeps { disks: &disks_fn },
            None,
            None,
        )
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ssm-filebased-out-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_delta_is_applied_across_parts_read_back_and_undone_byte_for_byte() {
        let dir = card("full");
        let out = scratch("full");
        let delta = out.join("x.delta");
        let before = flat(&dir);
        let expected = write_delta(&delta, &dir, Some("SWITCH2"));
        assert!(is_file_based(&load_delta(&delta).unwrap().0));
        let list = disks("SWITCH2", &dir, true, true);
        let report = run(&delta, list.clone(), "SWITCH2", &out.join("undo1"), false).unwrap();
        assert_eq!(report.status, ApplyStatus::Applied);
        assert!(report.verified);
        assert_eq!((report.ranges, report.bytes), (3, 4096 + 16384 + 8192));
        assert_eq!(
            flat(&dir),
            expected,
            "every written byte is where the delta said, nothing else changed"
        );
        // No file grew or shrank, and nothing new appeared in the folder.
        let mut names: Vec<String> = std::fs::read_dir(emmc(&dir))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, ["00", "01", "02", "BOOT0", "BOOT1"]);
        // Applying it again says it is already applied and writes nothing.
        let again = run(
            &delta,
            list.clone(),
            "SWITCH2",
            &out.join("undo-again"),
            false,
        )
        .unwrap();
        assert_eq!(again.status, ApplyStatus::AlreadyApplied);
        // The undo file puts the card back exactly.
        let undo = out.join("undo1");
        let (manifest, _) = load_delta(&undo).unwrap();
        assert_eq!(manifest.kind, "undo");
        assert!(
            is_file_based(&manifest),
            "the undo is bound to the same set"
        );
        let undone = run(&undo, list, "SWITCH2", &out.join("undo2"), false).unwrap();
        assert_eq!(undone.status, ApplyStatus::Applied);
        assert_eq!(flat(&dir), before, "the undo restores every byte");
    }

    #[test]
    fn a_dry_run_passes_the_gates_and_writes_nothing() {
        let dir = card("dry");
        let out = scratch("dry");
        let delta = out.join("x.delta");
        write_delta(&delta, &dir, Some("SWITCH2"));
        let before = flat(&dir);
        let report = run(
            &delta,
            disks("SWITCH2", &dir, true, true),
            "SWITCH2",
            &out.join("u"),
            true,
        )
        .unwrap();
        assert_eq!(report.status, ApplyStatus::DryRun);
        assert_eq!(flat(&dir), before);
        assert!(!out.join("u").exists());
    }

    #[test]
    fn every_gate_refuses_before_a_byte_is_written() {
        let _lock = crate::core::guard::lock_on_for_test();
        let dir = card("gates");
        let out = scratch("gates");
        let delta = out.join("x.delta");
        write_delta(&delta, &dir, Some("SWITCH2"));
        let before = flat(&dir);
        let code = |list: Vec<DiskInfo>, label: &str, n: &str| {
            run(&delta, list, label, &out.join(n), false)
                .unwrap_err()
                .code
        };
        assert_eq!(
            code(disks("SWITCH2", &dir, false, true), "SWITCH2", "u1"),
            GateCode::NotUsb
        );
        assert_eq!(
            code(disks("SWITCH2", &dir, true, false), "SWITCH2", "u2"),
            GateCode::NotMounted
        );
        assert_eq!(
            code(disks("OTHER", &dir, true, true), "OTHER", "u3"),
            GateCode::LabelNotOnDisk
        );
        assert_eq!(
            code(disks("OTHER", &dir, true, true), "SWITCH2", "u4"),
            GateCode::NoSuchCard
        );
        // The disk also carries the main card's label.
        let mut both = disks("SWITCH2", &dir, true, true);
        let mut main = both[0].partitions[0].clone();
        main.label = Some("SWITCH SD".into());
        main.mounted_at = vec![];
        both[0].partitions.push(main);
        assert_eq!(code(both, "SWITCH2", "u5"), GateCode::HoldsMainCard);
        assert_eq!(flat(&dir), before, "refusals never write");
        for n in ["u1", "u2", "u3", "u4", "u5"] {
            assert!(!out.join(n).exists(), "no undo file for a refused apply");
        }
    }

    #[test]
    fn the_main_card_and_a_label_less_delta_are_refused() {
        let _lock = crate::core::guard::lock_on_for_test();
        let dir = card("main");
        let out = scratch("main");
        let main_delta = out.join("main.delta");
        write_delta(&main_delta, &dir, Some("SWITCH SD"));
        let e = run(
            &main_delta,
            disks("SWITCH SD", &dir, true, true),
            "SWITCH SD",
            &out.join("u"),
            false,
        )
        .unwrap_err();
        assert_eq!(e.code, GateCode::DeltaTargetsMainCard);
        // Whatever name the caller gives the main card, the built-in label still refuses, and the caller's own label too.
        let mut req = request(&main_delta, "SWITCH SD", &out.join("u2"), false);
        req.main_label = "SOMETHING ELSE".into();
        let list = disks("SWITCH SD", &dir, true, true);
        let disks_fn = move || Ok(list.clone());
        let e = apply(&req, &FileDeps { disks: &disks_fn }, None, None).unwrap_err();
        assert_eq!(e.code, GateCode::DeltaTargetsMainCard);
        let own = out.join("own.delta");
        write_delta(&own, &dir, Some("SWITCH2"));
        let mut req = request(&own, "SWITCH2", &out.join("u3"), false);
        req.main_label = "switch2".into();
        let list = disks("SWITCH2", &dir, true, true);
        let disks_fn = move || Ok(list.clone());
        assert_eq!(
            apply(&req, &FileDeps { disks: &disks_fn }, None, None)
                .unwrap_err()
                .code,
            GateCode::DeltaTargetsMainCard
        );
        let nolabel = out.join("nolabel.delta");
        write_delta(&nolabel, &dir, None);
        let e = run(
            &nolabel,
            disks("SWITCH2", &dir, true, true),
            "SWITCH2",
            &out.join("u4"),
            false,
        )
        .unwrap_err();
        assert_eq!(e.code, GateCode::DeltaHasNoLabel);
        for n in ["u", "u2", "u3", "u4"] {
            assert!(!out.join(n).exists());
        }
    }

    #[test]
    fn a_delta_is_never_applied_to_another_set_of_files_or_to_a_card_that_changed() {
        let dir = card("layout");
        let out = scratch("layout");
        let delta = out.join("x.delta");
        write_delta(&delta, &dir, Some("SWITCH2"));
        let before = flat(&dir);
        let list = disks("SWITCH2", &dir, true, true);
        // The last part grew: the same card, but not the set the delta was built for.
        let tail = emmc(&dir).join("02");
        std::fs::write(&tail, pattern(SEG / 2 + 4096, 12)).unwrap();
        let e = run(&delta, list.clone(), "SWITCH2", &out.join("u1"), false).unwrap_err();
        assert_eq!(e.code, GateCode::LayoutMismatch);
        // A part went missing: the emuMMC cannot be used at all.
        std::fs::remove_file(&tail).unwrap();
        std::fs::write(&tail, pattern(SEG / 2, 12)).unwrap();
        std::fs::remove_file(emmc(&dir).join("01")).unwrap();
        let e = run(&delta, list.clone(), "SWITCH2", &out.join("u2"), false).unwrap_err();
        assert_eq!(e.code, GateCode::LayoutMismatch);
        assert!(e.message.contains("cannot be used"), "{}", e.message);
        // The same files with other bytes in a range: neither the old nor the new bytes, so nothing is written.
        std::fs::write(emmc(&dir).join("01"), pattern(SEG, 11)).unwrap();
        let mut other = std::fs::read(emmc(&dir).join("01")).unwrap();
        other[SEG as usize - 4096 + 10] ^= 0xff;
        std::fs::write(emmc(&dir).join("01"), &other).unwrap();
        let before_changed = flat(&dir);
        let e = run(&delta, list.clone(), "SWITCH2", &out.join("u3"), false).unwrap_err();
        assert_eq!(e.code, GateCode::CardChanged);
        assert_eq!(
            flat(&dir),
            before_changed,
            "a changed card is left exactly as it is"
        );
        assert_ne!(before_changed, before);
        // A card that no longer keeps files at all.
        std::fs::remove_dir_all(dir.join("emuMMC")).unwrap();
        let e = run(&delta, list, "SWITCH2", &out.join("u4"), false).unwrap_err();
        assert_eq!(e.code, GateCode::LayoutMismatch);
        for n in ["u1", "u2", "u3", "u4"] {
            assert!(!out.join(n).exists());
        }
    }

    #[test]
    fn a_delta_built_for_a_partition_or_an_image_file_is_not_a_file_based_delta() {
        let manifest = DeltaManifest {
            format: 1,
            kind: "install".into(),
            created: 1,
            tool: "t".into(),
            description: "d".into(),
            target: DeltaTarget {
                label: Some("SWITCHTEST".into()),
                source: "block_device".into(),
                device_size: 1,
                mbr_signature: "x".into(),
                first_sector_sha256: "y".into(),
                base_offset: 0,
                layout: None,
            },
            window: [0, 1],
            partitions: vec![],
            ranges: vec![],
            total_bytes: 0,
        };
        assert!(!is_file_based(&manifest));
        // A file-based card is refused for it with the exact reason.
        let dir = card("kind");
        let list = disks("SWITCHTEST", &dir, true, true);
        let e = select_file_target(&list, "SWITCHTEST", &manifest, MAIN_CARD_LABEL).unwrap_err();
        assert_eq!(e.code, GateCode::LayoutMismatch);
        assert!(
            e.message.contains("does not say which emuMMC files"),
            "{}",
            e.message
        );
    }

    #[test]
    fn the_plan_a_person_confirms_names_the_card_the_ranges_and_the_undo_file() {
        let dir = card("plan");
        let out = scratch("plan");
        let delta = out.join("x.delta");
        write_delta(&delta, &dir, Some("SWITCH2"));
        let list = disks("SWITCH2", &dir, true, true);
        let disks_fn = move || Ok(list.clone());
        let req = request(&delta, "SWITCH2", &out.join("undo"), false);
        let (_, target, plan) = preflight(&req, &FileDeps { disks: &disks_fn }).unwrap();
        assert_eq!((plan.ranges, plan.bytes), (3, 4096 + 16384 + 8192));
        assert_eq!(plan.disk, "/dev/fake");
        assert_eq!(
            plan.undo_file.as_deref(),
            Some(out.join("undo").to_str().unwrap())
        );
        assert_eq!(
            target.window(),
            (0, nandstore::GPP_OFFSET + SEG * 2 + SEG / 2)
        );
    }
}
