// ./src-tauri/src/core/imagetools.rs
//! Verified working copies of emuMMC images and the byte-for-byte comparison of an image with a card's
//! emuMMC partition (the commands `image-copy` and `image-verify`).
//! Operational Notes: both replace shell tools that did the same with `cp`, `dd` and a Python hasher. The
//! copy never overwrites, writes an owner-only new file, keeps zero runs sparse, checks free space first
//! and proves the copy identical by hashing both sides (a failed proof deletes the copy). The card
//! comparison is read-only: it opens the whole disk for reading and hashes the emuMMC partition's bytes.
//! A hash of empty input means the read failed, so a short read is an error, never a mismatch.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const CHUNK: usize = 1 << 20;
/// Free space kept beyond the copy itself.
pub const HEADROOM: u64 = 2 * 1024 * 1024 * 1024;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a copy proved.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CopyReport {
    pub source: String,
    pub copy: String,
    pub bytes: u64,
    pub sha256: String,
    /// Bytes that were all zero and were left as holes in the copy.
    pub sparse_bytes: u64,
    /// The source's `.sha256` file was used as the expected hash (otherwise the source was hashed).
    pub expected_from_file: bool,
}

/// Free bytes on the filesystem holding `dir` (None where this platform has no cheap way to ask).
pub fn available_bytes(dir: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: `stat` is plain old data filled in by statvfs; the path is a valid C string.
        unsafe {
            let mut stat: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(c.as_ptr(), &mut stat) != 0 {
                return None;
            }
            Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        None
    }
}

/// The first field of `SRC.sha256`, when that file exists next to the source.
fn recorded_hash(src: &Path) -> Option<String> {
    let mut name = src.file_name()?.to_os_string();
    name.push(".sha256");
    let text = std::fs::read_to_string(src.with_file_name(name)).ok()?;
    let first = text.split_whitespace().next()?.to_ascii_lowercase();
    (first.len() == 64 && first.chars().all(|c| c.is_ascii_hexdigit())).then_some(first)
}

fn sha256_of(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// Copies `src` to the NEW file `dst` and proves the copy identical. The source is only read.
/// `free_bytes` is the free space of the destination folder when known.
pub fn copy_image_verified(
    src: &Path,
    dst: &Path,
    free_bytes: Option<u64>,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<CopyReport, String> {
    let meta = std::fs::metadata(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a file", src.display()));
    }
    let size = meta.len();
    if size == 0 {
        return Err(format!("{} is empty", src.display()));
    }
    if dst.exists() || std::fs::symlink_metadata(dst).is_ok() {
        return Err(format!(
            "{} already exists; a copy never overwrites",
            dst.display()
        ));
    }
    if let Some(free) = free_bytes
        && free < size.saturating_add(HEADROOM)
    {
        return Err(format!(
            "not enough free space for {size} bytes plus {HEADROOM} bytes of headroom (only {free} free)"
        ));
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options
        .open(dst)
        .map_err(|e| format!("cannot create {}: {e}", dst.display()))?;
    let result = (|| -> Result<CopyReport, String> {
        let mut input = File::open(src).map_err(|e| format!("cannot open the source: {e}"))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; CHUNK];
        let mut done = 0u64;
        let mut sparse = 0u64;
        while done < size {
            let want = ((size - done) as usize).min(CHUNK);
            input
                .read_exact(&mut buf[..want])
                .map_err(|e| format!("short read of the source at byte {done}: {e}"))?;
            hasher.update(&buf[..want]);
            if buf[..want].iter().all(|b| *b == 0) {
                out.seek(SeekFrom::Current(want as i64))
                    .map_err(|e| format!("cannot write the copy: {e}"))?;
                sparse += want as u64;
            } else {
                out.write_all(&buf[..want])
                    .map_err(|e| format!("cannot write the copy: {e}"))?;
            }
            done += want as u64;
            progress(done, size);
        }
        out.set_len(size)
            .map_err(|e| format!("cannot size the copy: {e}"))?;
        out.sync_all()
            .map_err(|e| format!("cannot flush the copy: {e}"))?;
        let source_hash = hex(&hasher.finalize());
        let recorded = recorded_hash(src);
        let want = recorded.clone().unwrap_or_else(|| source_hash.clone());
        if want != source_hash {
            return Err(format!(
                "the source does not match its recorded hash (recorded {want}, read {source_hash}); the copy was removed"
            ));
        }
        let got = sha256_of(dst).map_err(|e| format!("cannot read the copy back: {e}"))?;
        if got != want {
            return Err(format!(
                "MISMATCH: expected {want}, the copy reads back as {got}; the copy was removed"
            ));
        }
        Ok(CopyReport {
            source: src.display().to_string(),
            copy: dst.display().to_string(),
            bytes: size,
            sha256: got,
            sparse_bytes: sparse,
            expected_from_file: recorded.is_some(),
        })
    })();
    drop(out);
    if result.is_err() {
        let _ = std::fs::remove_file(dst);
    }
    result
}

/// The outcome of comparing an image with a region of a device.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct VerifyReport {
    pub image: String,
    pub device: String,
    pub start: u64,
    pub bytes: u64,
    pub image_sha256: String,
    pub device_sha256: String,
    pub identical: bool,
}

/// Hashes the whole image and the same number of bytes of `device` from `start`, and compares.
/// Read-only on both. A short read of the device is an error (the card was removed or the offset is wrong).
pub fn compare_image_with_device(
    image: &Path,
    device: &Path,
    start: u64,
) -> Result<VerifyReport, String> {
    let size = std::fs::metadata(image)
        .map_err(|e| format!("cannot read {}: {e}", image.display()))?
        .len();
    if size == 0 {
        return Err(format!("{} is empty", image.display()));
    }
    let image_hash = sha256_of(image).map_err(|e| format!("cannot hash the image: {e}"))?;
    let (device_hash, count) = super::deltaapply::hash_path_range(device, start, Some(size))
        .map_err(|e| format!("cannot read the card: {}", e.message))?;
    if count != size {
        return Err(format!("short read: wanted {size} bytes, got {count}"));
    }
    Ok(VerifyReport {
        image: image.display().to_string(),
        device: device.display().to_string(),
        start,
        bytes: size,
        identical: image_hash == device_hash,
        image_sha256: image_hash,
        device_sha256: device_hash,
    })
}

/// Finds the attached card with this label and returns its disk path and its emuMMC partition's start
/// (partition type 0xe0). Read-only; no rights needed beyond reading the disk later.
pub fn emummc_of_card(
    disks: &[crate::platform::DiskInfo],
    label: &str,
) -> Result<(PathBuf, u64), String> {
    let disk = disks
        .iter()
        .find(|d| d.has_label(label))
        .ok_or_else(|| format!("no attached disk has a partition labelled {label}"))?;
    let mut emummc = disk.partitions.iter().filter(|p| p.is_emummc());
    match (emummc.next(), emummc.next()) {
        (Some(p), None) => Ok((PathBuf::from(&disk.path), p.start_bytes)),
        _ => Err(format!(
            "{} does not have exactly one emuMMC partition (type 0xe0)",
            disk.path
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{DiskInfo, PartInfo};

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ssm-imagetools-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn image(len: usize) -> Vec<u8> {
        let mut x = 99u64;
        let mut data: Vec<u8> = (0..len)
            .map(|_| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                (x >> 33) as u8
            })
            .collect();
        // A zero run of more than one chunk, to exercise the sparse path.
        let zero_from = CHUNK / 2;
        let zero_to = (zero_from + 2 * CHUNK).min(len);
        data[zero_from..zero_to].fill(0);
        data
    }

    #[test]
    fn a_copy_is_identical_sparse_where_possible_owner_only_and_never_overwrites() {
        let d = dir("copy");
        let src = d.join("a.img");
        let bytes = image(3 * CHUNK + 123);
        std::fs::write(&src, &bytes).unwrap();
        let dst = d.join("b.img");
        let mut last = (0, 0);
        let report = copy_image_verified(&src, &dst, None, &mut |a, b| last = (a, b)).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), bytes);
        assert_eq!(report.bytes, bytes.len() as u64);
        assert!(
            report.sparse_bytes >= CHUNK as u64,
            "{}",
            report.sparse_bytes
        );
        assert_eq!(last.0, last.1);
        assert!(!report.expected_from_file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let again = copy_image_verified(&src, &dst, None, &mut |_, _| {}).unwrap_err();
        assert!(again.contains("never overwrites"), "{again}");
        assert_eq!(
            std::fs::read(&dst).unwrap(),
            bytes,
            "the first copy is untouched"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_recorded_hash_file_is_the_expected_value_and_a_wrong_one_removes_the_copy() {
        let d = dir("recorded");
        let src = d.join("a.img");
        let bytes = image(CHUNK + 7);
        std::fs::write(&src, &bytes).unwrap();
        let good = hex(&Sha256::digest(&bytes));
        std::fs::write(d.join("a.img.sha256"), format!("{good}  a.img\n")).unwrap();
        let report = copy_image_verified(&src, &d.join("ok.img"), None, &mut |_, _| {}).unwrap();
        assert!(report.expected_from_file);
        std::fs::write(
            d.join("a.img.sha256"),
            format!("{}  a.img\n", "0".repeat(64)),
        )
        .unwrap();
        let error =
            copy_image_verified(&src, &d.join("bad.img"), None, &mut |_, _| {}).unwrap_err();
        assert!(error.contains("recorded hash"), "{error}");
        assert!(
            !d.join("bad.img").exists(),
            "a copy that cannot be proven is removed"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn too_little_free_space_and_a_missing_or_empty_source_are_refused_before_writing() {
        let d = dir("space");
        let src = d.join("a.img");
        std::fs::write(&src, vec![1u8; 4096]).unwrap();
        let error = copy_image_verified(
            &src,
            &d.join("c.img"),
            Some(4096 + HEADROOM - 1),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(error.contains("free space"), "{error}");
        assert!(!d.join("c.img").exists());
        assert!(
            copy_image_verified(&d.join("nope"), &d.join("c.img"), None, &mut |_, _| {}).is_err()
        );
        std::fs::write(d.join("empty"), b"").unwrap();
        assert!(
            copy_image_verified(&d.join("empty"), &d.join("c.img"), None, &mut |_, _| {}).is_err()
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_image_is_compared_with_the_same_bytes_inside_a_larger_device() {
        let d = dir("verify");
        let img = image(CHUNK + 4096);
        std::fs::write(d.join("e.img"), &img).unwrap();
        let mut device = vec![0x11u8; 8192];
        device.extend_from_slice(&img);
        device.extend_from_slice(&[0x22u8; 4096]);
        std::fs::write(d.join("card.bin"), &device).unwrap();
        let same = compare_image_with_device(&d.join("e.img"), &d.join("card.bin"), 8192).unwrap();
        assert!(same.identical);
        assert_eq!(same.bytes, img.len() as u64);
        let other = compare_image_with_device(&d.join("e.img"), &d.join("card.bin"), 4096).unwrap();
        assert!(!other.identical);
        // Reading past the end is an error, not a mismatch.
        let past = compare_image_with_device(
            &d.join("e.img"),
            &d.join("card.bin"),
            device.len() as u64 - 100,
        );
        assert!(past.is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_emummc_partition_of_a_labelled_card_is_found_and_ambiguity_is_refused() {
        let part = |i: u32, label: Option<&str>, kind: u8, start: u64| PartInfo {
            path: format!("/dev/x{i}"),
            index: i,
            label: label.map(str::to_string),
            fstype: None,
            start_bytes: start,
            size_bytes: 4096,
            mbr_type: Some(kind),
            mounted_at: vec![],
        };
        let disk = |parts: Vec<PartInfo>| DiskInfo {
            path: "/dev/x".into(),
            size_bytes: 1 << 20,
            model: None,
            usb: true,
            removable: true,
            partitions: parts,
        };
        let good = disk(vec![
            part(1, Some("TEST"), 0x0c, 4096),
            part(2, None, 0xe0, 65536),
        ]);
        assert_eq!(
            emummc_of_card(&[good], "TEST").unwrap(),
            (PathBuf::from("/dev/x"), 65536)
        );
        let two = disk(vec![
            part(1, Some("TEST"), 0x0c, 4096),
            part(2, None, 0xe0, 65536),
            part(3, None, 0xe0, 131072),
        ]);
        assert!(emummc_of_card(&[two], "TEST").is_err());
        assert!(
            emummc_of_card(&[], "TEST")
                .unwrap_err()
                .contains("no attached disk")
        );
    }
}
