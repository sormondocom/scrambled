//! Device enumeration via `IOCTL_STORAGE_QUERY_PROPERTY` and
//! `IOCTL_DISK_GET_LENGTH_INFO` against each `\\.\PhysicalDriveN`.
//!
//! Confirmed by testing against real hardware: on current Windows,
//! `CreateFile` on a `\\.\PhysicalDriveN` path fails with "Access is
//! denied" for a non-elevated process even with only `GENERIC_READ`
//! requested - unlike Explorer/PowerShell's drive listings, which go
//! through WMI (a privileged service) rather than opening the device
//! directly, so they don't need the *caller* elevated. This whole
//! backend, including plain enumeration, needs to run elevated.

use std::fs::OpenOptions;
use std::os::windows::io::AsRawHandle;

use scrambled_core::{DeviceInfo, DeviceKind, Result};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeAta, BusTypeNvme, BusTypeSata, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
};
use windows_sys::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
    DEVICE_SEEK_PENALTY_DESCRIPTOR, GET_LENGTH_INFORMATION, IOCTL_DISK_GET_LENGTH_INFO,
    IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
    VOLUME_DISK_EXTENTS,
};

use super::ioctl::{ioctl_raw, ioctl_typed_in, read_struct};

const MAX_DRIVES: u32 = 64;

pub fn enumerate_devices() -> Result<Vec<DeviceInfo>> {
    let boot_disk_number = boot_disk_number();
    let mut devices = Vec::new();

    for n in 0..MAX_DRIVES {
        let path = format!(r"\\.\PhysicalDrive{n}");
        let Ok(file) = OpenOptions::new().read(true).open(&path) else {
            continue;
        };
        let handle = file.as_raw_handle() as HANDLE;

        let Ok(size_bytes) = query_length(handle) else {
            continue;
        };
        if size_bytes == 0 {
            continue;
        }

        let (model, serial, bus_type) = query_device_descriptor(handle).unwrap_or_default();
        let incurs_seek_penalty = query_seek_penalty(handle).unwrap_or(true);

        let kind = if bus_type == BusTypeNvme {
            DeviceKind::NvmeSsd
        } else if bus_type == BusTypeAta || bus_type == BusTypeSata {
            if incurs_seek_penalty {
                DeviceKind::Hdd
            } else {
                DeviceKind::SataSsd
            }
        } else {
            DeviceKind::Unknown
        };

        devices.push(DeviceInfo {
            path,
            model,
            serial,
            kind,
            size_bytes,
            is_boot_device: boot_disk_number == Some(n),
        });
    }

    Ok(devices)
}

fn query_length(handle: HANDLE) -> Result<u64> {
    let mut out = [0u8; std::mem::size_of::<GET_LENGTH_INFORMATION>()];
    ioctl_raw(handle, IOCTL_DISK_GET_LENGTH_INFO, &[], &mut out)?;
    let info: GET_LENGTH_INFORMATION = read_struct(&out);
    Ok(info.Length as u64)
}

fn query_seek_penalty(handle: HANDLE) -> Result<bool> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut out = [0u8; std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>()];
    ioctl_typed_in(handle, IOCTL_STORAGE_QUERY_PROPERTY, &query, &mut out)?;
    let desc: DEVICE_SEEK_PENALTY_DESCRIPTOR = read_struct(&out);
    Ok(desc.IncursSeekPenalty)
}

/// (model, serial, bus type). A 1 KiB buffer is comfortably larger than
/// any real `STORAGE_DEVICE_DESCRIPTOR` plus its inline strings.
fn query_device_descriptor(handle: HANDLE) -> Result<(String, String, i32)> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut buf = [0u8; 1024];
    ioctl_typed_in(handle, IOCTL_STORAGE_QUERY_PROPERTY, &query, &mut buf)?;

    // SAFETY: buf was written by the ioctl above as a
    // STORAGE_DEVICE_DESCRIPTOR followed by its inline string data;
    // borrowed by reference (not copied) since the type isn't Copy.
    let desc = unsafe { &*(buf.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR) };
    let model = read_inline_cstr(&buf, desc.ProductIdOffset);
    let serial = read_inline_cstr(&buf, desc.SerialNumberOffset);
    Ok((model, serial, desc.BusType))
}

fn read_inline_cstr(buf: &[u8], offset: u32) -> String {
    let start = offset as usize;
    if offset == 0 || start >= buf.len() {
        return String::new();
    }
    let end = buf[start..]
        .iter()
        .position(|&b| b == 0)
        .map(|p| start + p)
        .unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[start..end]).trim().to_string()
}

/// Disk number backing the Windows installation (`%SystemDrive%`, e.g.
/// `C:`), found via `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`. Only looks
/// at the first extent, so a boot volume spanning multiple physical
/// disks (spanned/RAID volumes) won't be fully detected - an edge case,
/// not the common single-disk setup this is meant to protect.
fn boot_disk_number() -> Option<u32> {
    let drive = std::env::var("SystemDrive").ok()?;
    let volume_path = format!(r"\\.\{drive}");
    let file = OpenOptions::new().read(true).open(&volume_path).ok()?;
    let handle = file.as_raw_handle() as HANDLE;

    let mut buf =
        [0u8; std::mem::size_of::<VOLUME_DISK_EXTENTS>() + 8 * std::mem::size_of::<i64>()];
    ioctl_raw(handle, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut buf).ok()?;

    // SAFETY: not Copy, so borrowed by reference; only Extents[0] (a
    // field within the struct's own declared bound) is read.
    let extents = unsafe { &*(buf.as_ptr() as *const VOLUME_DISK_EXTENTS) };
    if extents.NumberOfDiskExtents == 0 {
        return None;
    }
    Some(extents.Extents[0].DiskNumber)
}
