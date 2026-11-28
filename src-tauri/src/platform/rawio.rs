// ./src-tauri/src/platform/rawio.rs
//! Opening devices: read-only access for hashing and identity checks, and the single guarded write.
//! Operational Notes: reads open the WHOLE disk read-only (the delta's offsets are absolute disk
//! offsets). The write opens the emuMMC PARTITION itself, so the kernel enforces the bounds and, on
//! Linux, `O_EXCL` makes the open fail when the partition is mounted or claimed by anything else:
//! two more gates on top of the checks in `core::deltaapply`. Windows has no node for an unknown
//! partition type, so it writes through the physical drive (with extended DASD I/O) and the volume
//! check in `windows.rs` stands in for `O_EXCL`. Raw Windows and macOS devices want sector-aligned
//! I/O; `AlignedReader` provides it for any positioned reader and is unit-tested with a mock that
//! rejects unaligned requests.
use crate::core::deltaapply::{DeviceReader, DeviceWriter};
use std::fs::File;
use std::io;

/// Best-effort "forget the cached pages of this file/device", so a following read comes from the
/// medium. A no-op where the platform has no such call.
pub fn drop_cache(file: &File) {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: plain syscall on a valid, open descriptor; the advice is a hint and cannot corrupt data.
        unsafe {
            libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = file;
    }
}

/// Positioned I/O whose offsets and lengths must be multiples of the sector size (raw Windows and
/// macOS devices).
pub trait AlignedIo {
    fn sector_size(&self) -> u64;
    fn device_size(&self) -> u64;
    /// `offset` and `buf.len()` are multiples of `sector_size()`.
    fn read_aligned(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
}

/// Turns sector-aligned I/O into the exact positioned reads the rest of the code uses.
pub struct AlignedReader<D: AlignedIo> {
    inner: D,
    block: bool,
}

impl<D: AlignedIo> AlignedReader<D> {
    pub fn new(inner: D, block: bool) -> Self {
        Self { inner, block }
    }
}

impl<D: AlignedIo> DeviceReader for AlignedReader<D> {
    fn size(&mut self) -> io::Result<u64> {
        Ok(self.inner.device_size())
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        if buf.is_empty() {
            return Ok(());
        }
        let end = offset
            .checked_add(buf.len() as u64)
            .filter(|e| *e <= self.inner.device_size())
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let sector = self.inner.sector_size().max(1);
        let start = offset / sector * sector;
        let stop = end.div_ceil(sector) * sector;
        let mut tmp = vec![0u8; (stop - start) as usize];
        self.inner.read_aligned(start, &mut tmp)?;
        let from = (offset - start) as usize;
        buf.copy_from_slice(&tmp[from..from + buf.len()]);
        Ok(())
    }

    fn is_block_device(&self) -> bool {
        self.block
    }
}

/// Opens a whole disk (or an image file) read-only on this platform.
pub fn open_reader(path: &std::path::Path) -> io::Result<Box<dyn DeviceReader>> {
    #[cfg(windows)]
    {
        if super::windows::is_physical_drive(path) {
            return super::windows::open_physical_reader(path);
        }
    }
    Ok(Box::new(crate::core::deltaapply::FileDevice::open_read(
        path,
    )?))
}

/// The guarded write handle onto a partition node: offsets are DISK offsets and are translated to the
/// partition; anything outside `[start, start + len)` is refused here as well.
pub struct PartitionWriter {
    file: File,
    start: u64,
    len: u64,
}

impl PartitionWriter {
    pub fn new(file: File, start: u64, len: u64) -> Self {
        Self { file, start, len }
    }
}

impl DeviceWriter for PartitionWriter {
    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        let end = offset
            .checked_add(data.len() as u64)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        if offset < self.start || end > self.start + self.len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "write outside the emuMMC partition refused",
            ));
        }
        let at = offset - self.start;
        #[cfg(unix)]
        {
            std::os::unix::fs::FileExt::write_all_at(&self.file, data, at)
        }
        #[cfg(windows)]
        {
            let mut done = 0usize;
            while done < data.len() {
                let n = std::os::windows::fs::FileExt::seek_write(
                    &self.file,
                    &data[done..],
                    at + done as u64,
                )?;
                if n == 0 {
                    return Err(io::ErrorKind::WriteZero.into());
                }
                done += n;
            }
            Ok(())
        }
    }

    fn sync(&mut self) -> io::Result<()> {
        self.file.sync_all()?;
        drop_cache(&self.file);
        Ok(())
    }
}

/// Opens the emuMMC partition node for writing. On Linux the open is exclusive: it fails with EBUSY if
/// the partition is mounted or claimed. The caller has already passed every gate.
#[cfg(unix)]
pub fn open_partition_writer(
    path: &str,
    start: u64,
    len: u64,
) -> io::Result<Box<dyn DeviceWriter>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true);
    #[cfg(target_os = "linux")]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_EXCL);
    let file = options.open(path)?;
    Ok(Box::new(PartitionWriter::new(file, start, len)))
}

/// Direct-I/O consistency check of a device region (Linux): reads the same region several times
/// bypassing the page cache and reports whether every pass gives the same digest. This is what
/// `device-hash --consistency` runs.
#[cfg(target_os = "linux")]
pub fn consistency_digests(
    path: &std::path::Path,
    start: u64,
    length: u64,
    passes: usize,
) -> io::Result<Vec<String>> {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::{FileExt, OpenOptionsExt};
    const BLOCK: usize = 1 << 20;
    // O_DIRECT needs an aligned buffer: over-allocate and slice to the next 4096 boundary.
    let mut raw = vec![0u8; BLOCK + 4096];
    let shift = raw.as_ptr().align_offset(4096);
    let mut out = Vec::new();
    for _ in 0..passes {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECT)
            .open(path)?;
        let mut hasher = Sha256::new();
        let mut done = 0u64;
        while done < length {
            let want = ((length - done) as usize).min(BLOCK);
            let buf = &mut raw[shift..shift + BLOCK];
            let n = file.read_at(buf, start + done)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "short direct read",
                ));
            }
            hasher.update(&buf[..n.min(want)]);
            done += n as u64;
        }
        out.push(
            hasher
                .finalize()
                .iter()
                .take(8)
                .map(|b| format!("{b:02x}"))
                .collect(),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device that refuses any request that is not sector aligned, like a raw Windows disk.
    struct Strict {
        data: Vec<u8>,
        sector: u64,
        calls: usize,
    }

    impl AlignedIo for Strict {
        fn sector_size(&self) -> u64 {
            self.sector
        }
        fn device_size(&self) -> u64 {
            self.data.len() as u64
        }
        fn read_aligned(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            self.calls += 1;
            if !offset.is_multiple_of(self.sector)
                || !(buf.len() as u64).is_multiple_of(self.sector)
            {
                return Err(io::Error::other("unaligned request"));
            }
            let o = offset as usize;
            buf.copy_from_slice(&self.data[o..o + buf.len()]);
            Ok(())
        }
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn unaligned_reads_are_served_from_aligned_requests() {
        for sector in [512u64, 4096] {
            let raw = data(64 * 1024);
            let mut reader = AlignedReader::new(
                Strict {
                    data: raw.clone(),
                    sector,
                    calls: 0,
                },
                true,
            );
            for (offset, len) in [
                (0usize, 512usize),
                (1, 10),
                (511, 2),
                (4095, 4097),
                (8192, 4096),
                (60000, 5536),
            ] {
                let mut buf = vec![0u8; len];
                reader.read_at(offset as u64, &mut buf).unwrap();
                assert_eq!(
                    buf,
                    raw[offset..offset + len],
                    "sector {sector} offset {offset} len {len}"
                );
            }
            // Past the end is an error, not a zero fill.
            let mut buf = vec![0u8; 10];
            assert!(reader.read_at(65530, &mut buf).is_err());
            assert!(reader.is_block_device());
            assert_eq!(reader.size().unwrap(), 65536);
        }
    }

    #[test]
    fn the_partition_writer_translates_offsets_and_refuses_anything_outside_the_partition() {
        let dir = std::env::temp_dir().join(format!("ssm-rawio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("part.img");
        std::fs::write(&path, vec![0u8; 16384]).unwrap();
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        // The partition starts at disk offset 1 MiB and is 16 KiB long.
        let mut writer = PartitionWriter::new(file, 1 << 20, 16384);
        writer.write_at((1 << 20) + 4096, &[7u8; 4096]).unwrap();
        writer.sync().unwrap();
        let back = std::fs::read(&path).unwrap();
        assert_eq!(&back[4096..8192], &[7u8; 4096]);
        assert_eq!(&back[..4096], &[0u8; 4096]);
        // Before, after and straddling the end are refused and change nothing.
        assert!(writer.write_at(0, &[1u8; 4096]).is_err());
        assert!(writer.write_at((1 << 20) + 16384, &[1u8; 4096]).is_err());
        assert!(writer.write_at((1 << 20) + 14336, &[1u8; 4096]).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), back);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
