//! Windows backend. Device enumeration via `IOCTL_STORAGE_QUERY_PROPERTY`;
//! erase commands via `IOCTL_ATA_PASS_THROUGH` / `IOCTL_SCSI_PASS_THROUGH_DIRECT`
//! for Secure Erase/HPA/DCO, and `IOCTL_STORAGE_PROTOCOL_COMMAND` for NVMe
//! Sanitize/Crypto Erase. Requires running elevated, and the target volume
//! must be dismounted/locked before any destructive ioctl.

use scrambled_core::{
    BlockDevice, DeviceInfo, EraseCapabilities, Result, ScrambledError, WipeMethod,
};

pub struct WindowsDevice {
    info: DeviceInfo,
}

/// Lets platform-agnostic callers say `platform::Device::open(info)`
/// without caring which concrete type backs it on this OS.
pub type Device = WindowsDevice;

impl WindowsDevice {
    pub fn open(info: DeviceInfo) -> Self {
        Self { info }
    }
}

impl BlockDevice for WindowsDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> Result<EraseCapabilities> {
        // TODO: IOCTL_STORAGE_QUERY_PROPERTY + ATA IDENTIFY passthrough.
        Err(ScrambledError::NotImplemented)
    }

    fn unhide_full_capacity(&mut self) -> Result<()> {
        // TODO: SET MAX ADDRESS / DCO via IOCTL_ATA_PASS_THROUGH.
        Err(ScrambledError::NotImplemented)
    }

    fn erase(&mut self, _method: WipeMethod, _progress: &mut dyn FnMut(f32)) -> Result<()> {
        Err(ScrambledError::NotImplemented)
    }

    fn verify(&mut self, _method: WipeMethod) -> Result<()> {
        Err(ScrambledError::NotImplemented)
    }
}

/// Enumerate physical drives (`\\.\PhysicalDriveN`) via `IOCTL_STORAGE_QUERY_PROPERTY`.
///
/// TODO: identify the boot/system volume's backing physical drive via
/// `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` so it can be excluded outside
/// the live-boot environment.
pub fn enumerate_devices() -> Result<Vec<DeviceInfo>> {
    Err(ScrambledError::NotImplemented)
}
