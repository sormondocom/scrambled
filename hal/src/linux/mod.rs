//! Linux backend. Device enumeration will walk `/sys/block`; erase
//! commands go through `SG_IO` (SCSI/ATA passthrough) for
//! Secure Erase/HPA/DCO and `/dev/nvmeX` admin-command ioctls for
//! NVMe Sanitize/Crypto Erase. This is the most complete backend since
//! Linux imposes the fewest restrictions on raw device access.

use scrambled_core::{BlockDevice, DeviceInfo, EraseCapabilities, Result, ScrambledError, WipeMethod};

pub struct LinuxDevice {
    info: DeviceInfo,
}

impl BlockDevice for LinuxDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> Result<EraseCapabilities> {
        // TODO: ATA IDENTIFY DEVICE / NVMe Identify via SG_IO ioctl.
        Err(ScrambledError::NotImplemented)
    }

    fn unhide_full_capacity(&mut self) -> Result<()> {
        // TODO: SET MAX ADDRESS (HPA) / DEVICE CONFIGURATION SET (DCO).
        Err(ScrambledError::NotImplemented)
    }

    fn erase(&mut self, _method: WipeMethod, _progress: &mut dyn FnMut(f32)) -> Result<()> {
        Err(ScrambledError::NotImplemented)
    }

    fn verify(&mut self, _method: WipeMethod) -> Result<()> {
        Err(ScrambledError::NotImplemented)
    }
}

/// Enumerate block devices visible to this machine.
///
/// TODO: walk `/sys/block/*`, read `device/model`, `device/serial`,
/// `size` (512-byte sectors), `queue/rotational` to distinguish HDD
/// from SSD, and detect the boot device via the root filesystem's
/// backing device.
pub fn enumerate_devices() -> Result<Vec<DeviceInfo>> {
    Err(ScrambledError::NotImplemented)
}
