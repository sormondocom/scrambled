//! macOS backend. System Integrity Protection blocks raw ATA/NVMe
//! passthrough on current macOS, so unlike the Linux/Windows backends
//! this one cannot issue firmware-level Secure Erase/Sanitize commands
//! directly. It wraps `diskutil secureErase` / APFS crypto-erase
//! instead, which is a real capability gap worth surfacing in the UI
//! rather than quietly degrading to a weaker method.

use scrambled_core::{
    BlockDevice, DeviceInfo, EraseCapabilities, Result, ScrambledError, WipeMethod,
};

pub struct MacOsDevice {
    info: DeviceInfo,
}

/// Lets platform-agnostic callers say `platform::Device::open(info)`
/// without caring which concrete type backs it on this OS.
pub type Device = MacOsDevice;

impl MacOsDevice {
    pub fn open(info: DeviceInfo) -> Self {
        Self { info }
    }
}

impl BlockDevice for MacOsDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> Result<EraseCapabilities> {
        // TODO: IOKit registry query (IOBlockStorageDevice properties).
        Err(ScrambledError::NotImplemented)
    }

    fn unhide_full_capacity(&mut self) -> Result<()> {
        // HPA/DCO manipulation is not exposed on macOS; nothing to do
        // beyond reporting that the capability doesn't exist here.
        Err(ScrambledError::Unsupported(
            "HPA/DCO removal is not exposed by macOS".into(),
        ))
    }

    fn erase(&mut self, _method: WipeMethod, _progress: &mut dyn FnMut(f32)) -> Result<()> {
        // TODO: shell out to `diskutil secureErase` / trigger APFS
        // crypto-erase, since direct firmware passthrough is blocked by SIP.
        Err(ScrambledError::NotImplemented)
    }

    fn verify(&mut self, _method: WipeMethod) -> Result<()> {
        Err(ScrambledError::NotImplemented)
    }
}

/// Enumerate devices via IOKit/DiskArbitration.
pub fn enumerate_devices() -> Result<Vec<DeviceInfo>> {
    Err(ScrambledError::NotImplemented)
}
