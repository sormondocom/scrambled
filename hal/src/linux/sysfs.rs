//! Device enumeration via sysfs. No root required to just list devices
//! and read their attributes (actually erasing one is a separate story).

use std::fs;
use std::path::Path;

use scrambled_core::{DeviceInfo, DeviceKind, Result};

pub fn enumerate_devices() -> Result<Vec<DeviceInfo>> {
    let boot_disk = boot_device_name();
    let mut devices = Vec::new();

    let read_dir = match fs::read_dir("/sys/block") {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(devices),
        Err(e) => return Err(e.into()),
    };

    for entry in read_dir {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let sys_path = entry.path();

        let size_sectors = read_u64(&sys_path.join("size")).unwrap_or(0);
        if size_sectors == 0 {
            continue;
        }
        let size_bytes = size_sectors * 512;

        let model = read_string(&sys_path.join("device/model")).unwrap_or_default();
        let serial = read_string(&sys_path.join("device/serial")).unwrap_or_default();
        let rotational = read_u64(&sys_path.join("queue/rotational")).unwrap_or(1);

        let kind = if name.starts_with("nvme") {
            DeviceKind::NvmeSsd
        } else if rotational == 0 {
            DeviceKind::SataSsd
        } else if name.starts_with("sd") || name.starts_with("hd") || name.starts_with("vd") {
            DeviceKind::Hdd
        } else {
            DeviceKind::Unknown
        };

        let is_boot_device = boot_disk.as_deref() == Some(name.as_str());

        devices.push(DeviceInfo {
            path: format!("/dev/{name}"),
            model,
            serial,
            kind,
            size_bytes,
            is_boot_device,
        });
    }

    devices.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(devices)
}

fn read_string(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn read_u64(path: &Path) -> Option<u64> {
    read_string(path)?.parse().ok()
}

/// Name of the whole-disk device backing the root filesystem (e.g. `sda`,
/// `nvme0n1`), or `None` if it can't be determined (e.g. an overlay/tmpfs
/// root, as in a container). This only covers "/" being on a real block
/// device; the live-boot ISO is the supported way to wipe the disk the
/// tool itself is running from.
fn boot_device_name() -> Option<String> {
    let mounts = fs::read_to_string("/proc/mounts").ok()?;
    for line in mounts.lines() {
        let mut fields = line.split_whitespace();
        let device = fields.next()?;
        let mount_point = fields.next()?;
        if mount_point == "/" && device.starts_with("/dev/") {
            let name = device.trim_start_matches("/dev/");
            return Some(disk_name_for(name));
        }
    }
    None
}

/// Given a block device name that might be a partition (`sda2`,
/// `nvme0n1p2`), resolve it to the whole-disk device name (`sda`,
/// `nvme0n1`) by checking whether sysfs marks it as a partition and, if
/// so, walking up to its parent directory.
fn disk_name_for(block_name: &str) -> String {
    let class_path = format!("/sys/class/block/{block_name}");
    if let Ok(real) = fs::canonicalize(&class_path) {
        if real.join("partition").exists() {
            if let Some(name) = real.parent().and_then(|p| p.file_name()) {
                return name.to_string_lossy().into_owned();
            }
        }
    }
    block_name.to_string()
}

#[cfg(test)]
mod tests {
    use super::disk_name_for;

    #[test]
    fn falls_back_to_input_name_when_sysfs_is_unavailable() {
        // On a machine with no such device this can't resolve anything
        // real; it should degrade to returning the name unchanged rather
        // than erroring.
        assert_eq!(disk_name_for("nonexistent999"), "nonexistent999");
    }
}
