//! Device enumeration via `diskutil`'s `-plist` output, parsed with the
//! `plist` crate rather than scraping the human-readable text format.
//! Key names (`WholeDisks`, `DeviceNode`, `MediaName`, `TotalSize`,
//! `SolidState`, `BusProtocol`, `ParentWholeDisk`, ...) are confirmed
//! against two independent, long-maintained production tools that
//! parse this exact output - Google's `gmacpyutil`/`macdisk.py` and
//! the `munkireport-php` disk report script - rather than guessed,
//! since nothing here can be run or tested against a real Mac in this
//! environment.
//!
//! `diskutil secureErase` (the one path that could have offered a
//! firmware-ish Purge-equivalent here) is deliberately not used: it
//! was deprecated in Catalina with an explicit "no longer considered
//! safe" warning in Apple's own man page, and removed entirely in
//! Ventura. Software overwrite is the erase path this backend offers.

use std::process::Command;

use plist::Value;
use scrambled_core::{DeviceInfo, DeviceKind, Result, ScrambledError};

const DISKUTIL: &str = "/usr/sbin/diskutil";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DiskInfo {
    pub device_node: String,
    pub media_name: String,
    pub total_size: u64,
    pub solid_state: bool,
    pub bus_protocol: String,
    pub parent_whole_disk: Option<String>,
}

fn run_diskutil(args: &[&str]) -> Result<Value> {
    let output = Command::new(DISKUTIL).args(args).output()?;
    if !output.status.success() {
        return Err(ScrambledError::Unsupported(format!(
            "diskutil {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Value::from_reader_xml(output.stdout.as_slice()).map_err(|e| {
        ScrambledError::Unsupported(format!("failed to parse diskutil plist output: {e}"))
    })
}

/// Identifiers of every whole (physical) disk - `diskutil list -plist`'s
/// `WholeDisks` array already excludes partitions, so no extra
/// filtering is needed.
pub fn list_whole_disks() -> Result<Vec<String>> {
    let value = run_diskutil(&["list", "-plist"])?;
    parse_whole_disks(&value)
}

pub fn parse_whole_disks(value: &Value) -> Result<Vec<String>> {
    let array = value
        .as_dictionary()
        .and_then(|d| d.get("WholeDisks"))
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ScrambledError::Unsupported("diskutil list -plist: missing WholeDisks".into())
        })?;
    Ok(array
        .iter()
        .filter_map(Value::as_string)
        .map(str::to_string)
        .collect())
}

pub fn disk_info(identifier: &str) -> Result<DiskInfo> {
    let value = run_diskutil(&["info", "-plist", identifier])?;
    parse_disk_info(&value)
}

pub fn parse_disk_info(value: &Value) -> Result<DiskInfo> {
    let dict = value.as_dictionary().ok_or_else(|| {
        ScrambledError::Unsupported("diskutil info -plist: not a dictionary".into())
    })?;

    let string_at = |key: &str| {
        dict.get(key)
            .and_then(Value::as_string)
            .unwrap_or_default()
            .to_string()
    };

    Ok(DiskInfo {
        device_node: string_at("DeviceNode"),
        media_name: string_at("MediaName"),
        total_size: dict
            .get("TotalSize")
            .and_then(Value::as_unsigned_integer)
            .unwrap_or(0),
        solid_state: dict
            .get("SolidState")
            .and_then(Value::as_boolean)
            .unwrap_or(false),
        bus_protocol: string_at("BusProtocol"),
        parent_whole_disk: dict
            .get("ParentWholeDisk")
            .and_then(Value::as_string)
            .map(str::to_string),
    })
}

/// Whole-disk identifier backing "/", via `ParentWholeDisk` - `diskutil
/// info` accepts a mount point path directly, same as a device
/// identifier.
pub fn boot_disk_identifier() -> Option<String> {
    let value = run_diskutil(&["info", "-plist", "/"]).ok()?;
    parse_disk_info(&value).ok()?.parent_whole_disk
}

/// `BusProtocol` + `SolidState` -> our coarse device-kind model. Bus
/// values seen in the wild: "PCI-Express" (NVMe on Apple Silicon/T2
/// Macs), "SATA"/"Serial ATA", "USB", "Thunderbolt", "Disk Image" (an
/// `hdiutil`-attached image, as used by this project's own CI).
pub fn classify(info: &DiskInfo) -> DeviceKind {
    match info.bus_protocol.as_str() {
        "PCI-Express" => DeviceKind::NvmeSsd,
        "SATA" | "Serial ATA" => {
            if info.solid_state {
                DeviceKind::SataSsd
            } else {
                DeviceKind::Hdd
            }
        }
        _ => DeviceKind::Unknown,
    }
}

pub fn enumerate_devices() -> Result<Vec<DeviceInfo>> {
    let whole_disks = list_whole_disks()?;
    let boot_disk = boot_disk_identifier();

    let mut devices = Vec::new();
    for id in whole_disks {
        let Ok(info) = disk_info(&id) else {
            continue;
        };
        if info.total_size == 0 {
            continue;
        }
        let kind = classify(&info);
        devices.push(DeviceInfo {
            path: info.device_node,
            model: info.media_name,
            // diskutil's standard info dict doesn't reliably expose a
            // hardware serial for every bus type, so this is left
            // empty rather than guessing at a key that may not exist.
            serial: String::new(),
            kind,
            size_bytes: info.total_size,
            is_boot_device: boot_disk.as_deref() == Some(id.as_str()),
        });
    }
    Ok(devices)
}

/// `/dev/diskN` -> `/dev/rdiskN`, the raw/character device bypassing
/// the buffer cache - the conventional device to use for direct I/O on
/// Darwin (`/dev/diskN` is the buffered block device).
pub fn raw_device_path(device_node: &str) -> String {
    device_node.replacen("/dev/", "/dev/r", 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST_FIXTURE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>AllDisks</key>
    <array>
        <string>disk0</string>
        <string>disk0s1</string>
        <string>disk1</string>
    </array>
    <key>WholeDisks</key>
    <array>
        <string>disk0</string>
        <string>disk1</string>
    </array>
</dict>
</plist>
"#;

    const INFO_FIXTURE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>DeviceIdentifier</key>
    <string>disk0</string>
    <key>DeviceNode</key>
    <string>/dev/disk0</string>
    <key>MediaName</key>
    <string>APPLE SSD AP0512Q</string>
    <key>TotalSize</key>
    <integer>500277790720</integer>
    <key>SolidState</key>
    <true/>
    <key>Internal</key>
    <true/>
    <key>BusProtocol</key>
    <string>PCI-Express</string>
    <key>WholeDisk</key>
    <true/>
</dict>
</plist>
"#;

    const BOOT_INFO_FIXTURE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>DeviceIdentifier</key>
    <string>disk0s1</string>
    <key>ParentWholeDisk</key>
    <string>disk0</string>
</dict>
</plist>
"#;

    fn parse(xml: &str) -> Value {
        Value::from_reader_xml(xml.as_bytes()).expect("fixture should parse")
    }

    #[test]
    fn parses_whole_disks() {
        let disks = parse_whole_disks(&parse(LIST_FIXTURE)).unwrap();
        assert_eq!(disks, vec!["disk0".to_string(), "disk1".to_string()]);
    }

    #[test]
    fn parses_disk_info() {
        let info = parse_disk_info(&parse(INFO_FIXTURE)).unwrap();
        assert_eq!(info.device_node, "/dev/disk0");
        assert_eq!(info.media_name, "APPLE SSD AP0512Q");
        assert_eq!(info.total_size, 500_277_790_720);
        assert!(info.solid_state);
        assert_eq!(info.bus_protocol, "PCI-Express");
    }

    #[test]
    fn parses_parent_whole_disk_for_boot_detection() {
        let info = parse_disk_info(&parse(BOOT_INFO_FIXTURE)).unwrap();
        assert_eq!(info.parent_whole_disk, Some("disk0".to_string()));
    }

    #[test]
    fn classifies_pcie_as_nvme() {
        let info = parse_disk_info(&parse(INFO_FIXTURE)).unwrap();
        assert_eq!(classify(&info), DeviceKind::NvmeSsd);
    }

    #[test]
    fn classifies_sata_hdd_vs_ssd_by_solid_state() {
        let mut info = DiskInfo {
            bus_protocol: "SATA".into(),
            solid_state: false,
            ..Default::default()
        };
        assert_eq!(classify(&info), DeviceKind::Hdd);
        info.solid_state = true;
        assert_eq!(classify(&info), DeviceKind::SataSsd);
    }

    #[test]
    fn classifies_disk_image_as_unknown() {
        let info = DiskInfo {
            bus_protocol: "Disk Image".into(),
            ..Default::default()
        };
        assert_eq!(classify(&info), DeviceKind::Unknown);
    }

    #[test]
    fn raw_device_path_inserts_r_after_dev() {
        assert_eq!(raw_device_path("/dev/disk0"), "/dev/rdisk0");
        assert_eq!(raw_device_path("/dev/disk12"), "/dev/rdisk12");
    }
}
