// ./src-tauri/src/platform/windows.rs
//! Windows disk enumeration, raw access and elevation through the Win32 APIs.
//! Operational Notes: disks are `\\.\PhysicalDriveN`. Listing needs no administrator rights: the bus
//! type, size and removable flag come from `IOCTL_STORAGE_QUERY_PROPERTY` on a handle opened with no
//! access, and labels, file systems and mount points come from the volume APIs. The partition TYPE
//! (0xe0 = emuMMC) needs a read of the first sector, which Windows only allows to administrators, so an
//! unprivileged listing shows such a card without the emuMMC flag and the elevated apply (which runs the
//! gates itself from the bytes) is the authority. Raw reads must be sector aligned (`AlignedReader`);
//! the write goes through the physical drive with extended DASD I/O, after proving that no mounted
//! volume overlaps the emuMMC window. Elevation is `ShellExecuteExW` with the `runas` verb (UAC).
//! The size comes from `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`, which works with a no-access handle;
//! `IOCTL_DISK_GET_LENGTH_INFO` needs read access and made an unprivileged listing skip every card.
//! Status: cross-compiled (`cargo check --target x86_64-pc-windows-gnu`) and, for listing, card
//! classification and read-only status, run on Windows Server with a real card forwarded by PeriWire
//! (2026-12-06). The raw write path has not been executed on Windows yet. See docs/TOOLKIT_ROADMAP.md,
//! "Platform verification", for how to verify the rest on a Windows machine.
use super::rawio::{AlignedIo, AlignedReader};
use super::{DiskInfo, PartInfo, SECTOR, parse_mbr};
use crate::core::deltaapply::{DeviceReader, DeviceWriter};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, FALSE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, FindFirstVolumeW, FindNextVolumeW,
    FindVolumeClose, GetVolumeInformationW, GetVolumePathNamesForVolumeNameW, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DISK_EXTENT, DISK_GEOMETRY_EX, GET_LENGTH_INFORMATION, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
    IOCTL_DISK_GET_LENGTH_INFO, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY, StorageDeviceProperty, VOLUME_DISK_EXTENTS,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// `FSCTL_ALLOW_EXTENDED_DASD_IO` (winioctl.h): lets a raw handle address the whole disk.
const FSCTL_ALLOW_EXTENDED_DASD_IO: u32 = 0x0009_0083;
/// `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` = CTL_CODE(IOCTL_VOLUME_BASE 'V', 0, METHOD_BUFFERED, FILE_ANY_ACCESS);
/// a macro in winioctl.h, so the metadata has no constant for it.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
/// STORAGE_BUS_TYPE::BusTypeUsb.
const BUS_TYPE_USB: i32 = 7;
const MAX_DISKS: u32 = 32;

pub fn physical_drive_path(number: u32) -> String {
    format!(r"\\.\PhysicalDrive{number}")
}

pub fn is_physical_drive(path: &Path) -> bool {
    path.to_string_lossy()
        .to_ascii_lowercase()
        .starts_with(r"\\.\physicaldrive")
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn ioctl<T>(file: &File, code: u32, input: Option<&[u8]>, out: &mut T) -> io::Result<u32> {
    let mut returned = 0u32;
    let (in_ptr, in_len) = input.map_or((std::ptr::null(), 0), |i| {
        (i.as_ptr().cast(), i.len() as u32)
    });
    // SAFETY: the handle is valid for the call; `out` is a properly sized, writable value of type T
    // that the driver fills for at most size_of::<T>() bytes; the overlapped pointer is null (sync).
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as HANDLE,
            code,
            in_ptr,
            in_len,
            (out as *mut T).cast(),
            std::mem::size_of::<T>() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(returned)
    }
}

fn open_access(path: &str, access: u32, write: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options
        .access_mode(access)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    if write {
        options.write(true);
    }
    options.open(path)
}

/// A raw physical drive read through sector-aligned requests.
pub struct WinDisk {
    file: File,
    sector: u64,
    size: u64,
}

impl WinDisk {
    pub fn open_read(path: &str) -> io::Result<Self> {
        // GENERIC_READ = 0x80000000
        let file = open_access(path, 0x8000_0000, false)?;
        let mut geometry: DISK_GEOMETRY_EX = unsafe { std::mem::zeroed() };
        ioctl(&file, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, None, &mut geometry)?;
        let mut length: GET_LENGTH_INFORMATION = unsafe { std::mem::zeroed() };
        ioctl(&file, IOCTL_DISK_GET_LENGTH_INFO, None, &mut length)?;
        Ok(Self {
            file,
            sector: u64::from(geometry.Geometry.BytesPerSector).max(SECTOR),
            size: length.Length as u64,
        })
    }
}

impl AlignedIo for WinDisk {
    fn sector_size(&self) -> u64 {
        self.sector
    }

    fn device_size(&self) -> u64 {
        self.size
    }

    fn read_aligned(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let mut done = 0usize;
        while done < buf.len() {
            let n = self
                .file
                .seek_read(&mut buf[done..], offset + done as u64)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            done += n;
        }
        Ok(())
    }
}

pub fn open_physical_reader(path: &Path) -> io::Result<Box<dyn DeviceReader>> {
    let disk = WinDisk::open_read(&path.to_string_lossy())?;
    Ok(Box::new(AlignedReader::new(disk, true)))
}

/// The guarded write handle onto a physical drive. Offsets are absolute disk offsets; the apply step
/// has already limited them to the emuMMC window.
pub struct DiskWriter {
    file: File,
}

impl DeviceWriter for DiskWriter {
    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        let mut done = 0usize;
        while done < data.len() {
            let n = self.file.seek_write(&data[done..], offset + done as u64)?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            done += n;
        }
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
}

/// Opens `\\.\PhysicalDriveN` for writing (administrator rights required).
pub fn open_physical_writer(path: &str) -> io::Result<Box<dyn DeviceWriter>> {
    // GENERIC_READ | GENERIC_WRITE
    let file = open_access(path, 0xC000_0000, true)?;
    let mut nothing = [0u8; 0];
    // Extended DASD I/O lets the handle address sectors outside any mounted volume. Failure is not
    // fatal: some drivers accept the writes without it.
    let _ = ioctl(&file, FSCTL_ALLOW_EXTENDED_DASD_IO, None, &mut nothing);
    Ok(Box::new(DiskWriter { file }))
}

/// Query the storage descriptor of an open drive: (is USB, removable, vendor + product text).
fn query_descriptor(file: &File) -> io::Result<(bool, bool, Option<String>)> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    // SAFETY: STORAGE_PROPERTY_QUERY is plain data; viewing it as bytes for the call is sound.
    let bytes = unsafe {
        std::slice::from_raw_parts(
            (&query as *const STORAGE_PROPERTY_QUERY).cast::<u8>(),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>(),
        )
    };
    // The descriptor is followed by the strings it indexes: give it room.
    let mut buffer = [0u8; 1024];
    let mut returned = 0u32;
    // SAFETY: valid handle, input and output buffers of the sizes passed.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as HANDLE,
            IOCTL_STORAGE_QUERY_PROPERTY,
            bytes.as_ptr().cast(),
            bytes.len() as u32,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the buffer is at least as large as the descriptor header and was filled by the driver.
    let descriptor = unsafe { &*(buffer.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>()) };
    let text = |offset: u32| -> Option<String> {
        (offset != 0 && (offset as usize) < buffer.len()).then(|| {
            let tail = &buffer[offset as usize..];
            let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
            String::from_utf8_lossy(&tail[..end]).trim().to_string()
        })
    };
    let model = [
        text(descriptor.VendorIdOffset),
        text(descriptor.ProductIdOffset),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    Ok((
        descriptor.BusType == BUS_TYPE_USB,
        descriptor.RemovableMedia != 0, // a byte flag (BOOLEAN) in windows-sys 0.101; it was a bool in 0.61
        (!model.is_empty()).then_some(model),
    ))
}

/// One mounted volume and where it lies on which disk.
#[derive(Debug, Clone)]
pub struct VolumeInfo {
    pub guid_path: String,
    pub label: Option<String>,
    pub fstype: Option<String>,
    pub mounts: Vec<String>,
    pub disk_number: u32,
    pub start: u64,
    pub length: u64,
}

/// Every volume with its extent on a physical disk (no administrator rights needed).
pub fn volumes() -> Vec<VolumeInfo> {
    let mut out = Vec::new();
    let mut name = [0u16; 260];
    // SAFETY: buffer and length match; the find handle is closed below.
    let handle = unsafe { FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32) };
    if handle == INVALID_HANDLE_VALUE {
        return out;
    }
    loop {
        let guid_path = from_wide(&name);
        if let Some(volume) = describe_volume(&guid_path) {
            out.push(volume);
        }
        // SAFETY: as above.
        if unsafe { FindNextVolumeW(handle, name.as_mut_ptr(), name.len() as u32) } == 0 {
            break;
        }
    }
    // SAFETY: closing the handle FindFirstVolumeW returned.
    unsafe { FindVolumeClose(handle) };
    out
}

fn describe_volume(guid_path: &str) -> Option<VolumeInfo> {
    // The device path form has no trailing backslash.
    let device = guid_path.trim_end_matches('\\');
    let file = open_access(device, 0, false).ok()?;
    #[repr(C)]
    struct Extents {
        header: VOLUME_DISK_EXTENTS,
        more: [DISK_EXTENT; 7],
    }
    // SAFETY: plain data, zero is a valid starting state.
    let mut extents: Extents = unsafe { std::mem::zeroed() };
    ioctl(
        &file,
        IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
        None,
        &mut extents,
    )
    .ok()?;
    if extents.header.NumberOfDiskExtents == 0 {
        return None;
    }
    let extent = extents.header.Extents[0];
    let root = wide(guid_path);
    let mut label = [0u16; 261];
    let mut fs = [0u16; 261];
    // SAFETY: buffers and lengths match; unused outputs are null.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fs.as_mut_ptr(),
            fs.len() as u32,
        )
    };
    let (label, fstype) = if ok != 0 {
        (
            Some(from_wide(&label)).filter(|s| !s.is_empty()),
            Some(from_wide(&fs)).filter(|s| !s.is_empty()),
        )
    } else {
        (None, None)
    };
    let mut names = vec![0u16; 1024];
    let mut returned = 0u32;
    // SAFETY: buffer and length match.
    let ok = unsafe {
        GetVolumePathNamesForVolumeNameW(
            root.as_ptr(),
            names.as_mut_ptr(),
            names.len() as u32,
            &mut returned,
        )
    };
    let mounts = if ok != 0 {
        names
            .split(|&c| c == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf16_lossy(s))
            .collect()
    } else {
        Vec::new()
    };
    Some(VolumeInfo {
        guid_path: guid_path.to_string(),
        label,
        fstype,
        mounts,
        disk_number: extent.DiskNumber,
        start: extent.StartingOffset.max(0) as u64,
        length: extent.ExtentLength.max(0) as u64,
    })
}

/// Volumes of `disk_number` that overlap the byte window: any of them mounted there would make a raw
/// write unsafe, so the elevated apply refuses.
pub fn volumes_overlapping(disk_number: u32, window: (u64, u64)) -> Vec<VolumeInfo> {
    volumes()
        .into_iter()
        .filter(|v| {
            v.disk_number == disk_number && v.start < window.1 && v.start + v.length > window.0
        })
        .collect()
}

/// Lists the physical disks. Needs no administrator rights; the emuMMC flag needs them (see the module
/// notes) and is left unset when the first sector cannot be read.
pub fn enumerate() -> io::Result<Vec<DiskInfo>> {
    let all_volumes = volumes();
    let mut disks = Vec::new();
    for n in 0..MAX_DISKS {
        let path = physical_drive_path(n);
        let Ok(probe) = open_access(&path, 0, false) else {
            continue;
        };
        let Ok((usb, removable, model)) = query_descriptor(&probe) else {
            continue;
        };
        // The size comes from the drive geometry, which any handle may ask for: IOCTL_DISK_GET_LENGTH_INFO needs read
        // access and failed with "access denied" on this no-access handle, so every disk was skipped (found on a Windows
        // Server 2025 guest with a real card, 2026-12-06).
        let mut geometry: DISK_GEOMETRY_EX = unsafe { std::mem::zeroed() };
        if ioctl(
            &probe,
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            None,
            &mut geometry,
        )
        .is_err()
        {
            continue;
        }
        let size_bytes = geometry.DiskSize as u64;
        // Partition types from the MBR when the first sector is readable (administrator).
        let mbr = WinDisk::open_read(&path)
            .ok()
            .and_then(|d| {
                let mut r = AlignedReader::new(d, true);
                let mut sector = [0u8; 512];
                r.read_at(0, &mut sector).ok()?;
                parse_mbr(&sector)
            })
            .unwrap_or_default();
        let mut partitions: Vec<PartInfo> = all_volumes
            .iter()
            .filter(|v| v.disk_number == n)
            .map(|v| PartInfo {
                path: v.guid_path.clone(),
                index: mbr
                    .iter()
                    .find(|p| p.start_bytes == v.start)
                    .map_or(0, |p| p.index),
                label: v.label.clone(),
                fstype: v.fstype.clone(),
                start_bytes: v.start,
                size_bytes: v.length,
                mbr_type: mbr
                    .iter()
                    .find(|p| p.start_bytes == v.start)
                    .map(|p| p.mbr_type),
                mounted_at: v.mounts.clone(),
            })
            .collect();
        // Partitions without a Windows volume (the emuMMC partition) come from the MBR.
        for p in &mbr {
            if !partitions.iter().any(|x| x.start_bytes == p.start_bytes) {
                partitions.push(PartInfo {
                    path: String::new(),
                    index: p.index,
                    label: None,
                    fstype: None,
                    start_bytes: p.start_bytes,
                    size_bytes: p.size_bytes,
                    mbr_type: Some(p.mbr_type),
                    mounted_at: Vec::new(),
                });
            }
        }
        partitions.sort_by_key(|p| p.start_bytes);
        disks.push(DiskInfo {
            path,
            size_bytes,
            model,
            usb,
            removable,
            partitions,
        });
    }
    Ok(disks)
}

/// The number in `\\.\PhysicalDriveN`.
pub fn drive_number(path: &str) -> Option<u32> {
    path.to_ascii_lowercase()
        .strip_prefix(r"\\.\physicaldrive")?
        .parse()
        .ok()
}

// ---------------------------------------------------------------------------------------------
// Elevation

/// True when the process token is elevated (running as administrator).
pub fn is_elevated() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of the current process is always valid; the token is closed below.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation: TOKEN_ELEVATION = std::mem::zeroed();
        let mut returned = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// Runs `exe` with `parameters` through the UAC prompt (`runas`), waits for it and returns its exit code.
pub fn shell_execute_runas(exe: &Path, parameters: &str) -> io::Result<i32> {
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(parameters);
    // SAFETY: SHELLEXECUTEINFOW is plain data; the wide strings outlive the call.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = SW_HIDE;
        if ShellExecuteExW(&mut info) == FALSE {
            let error = io::Error::last_os_error();
            // ERROR_CANCELLED (1223): the person declined the UAC prompt.
            return Err(if error.raw_os_error() == Some(1223) {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "administrator rights were not granted",
                )
            } else {
                error
            });
        }
        let process = info.hProcess;
        WaitForSingleObject(process, INFINITE);
        let mut code = 0u32;
        GetExitCodeProcess(process, &mut code);
        CloseHandle(process);
        Ok(code as i32)
    }
}

/// Opens a path for a handle-based check (kept for the gate that proves a volume can be locked).
#[allow(dead_code)]
fn open_for_lock(path: &str) -> io::Result<HANDLE> {
    let wide_path = wide(path);
    // SAFETY: the string is NUL terminated and outlives the call.
    let handle = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            0xC000_0000,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_drive_paths_round_trip() {
        assert_eq!(physical_drive_path(3), r"\\.\PhysicalDrive3");
        assert_eq!(drive_number(r"\\.\PhysicalDrive12"), Some(12));
        assert_eq!(drive_number(r"\\.\physicaldrive2"), Some(2));
        assert_eq!(drive_number(r"C:\x"), None);
        assert!(is_physical_drive(Path::new(r"\\.\PhysicalDrive0")));
        assert!(!is_physical_drive(Path::new(r"C:\image.img")));
    }
}
