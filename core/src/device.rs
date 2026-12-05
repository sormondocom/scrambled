use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::method::WipeMethod;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    Hdd,
    SataSsd,
    NvmeSsd,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub path: String,
    pub model: String,
    pub serial: String,
    pub kind: DeviceKind,
    pub size_bytes: u64,
    pub is_boot_device: bool,
}

/// Erase-related capabilities a device may report, discovered via
/// IDENTIFY DEVICE (ATA) or Identify Controller/Namespace (NVMe).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct EraseCapabilities {
    pub supports_ata_secure_erase: bool,
    pub supports_ata_secure_erase_enhanced: bool,
    pub supports_nvme_sanitize: bool,
    pub supports_nvme_crypto_erase: bool,
    pub supports_sata_security_feature_set: bool,
    pub has_hpa: bool,
    pub has_dco: bool,
    pub native_max_sectors: Option<u64>,
    pub reported_max_sectors: Option<u64>,
}

impl EraseCapabilities {
    pub fn hidden_area_present(&self) -> bool {
        self.has_hpa
            || self.has_dco
            || matches!(
                (self.native_max_sectors, self.reported_max_sectors),
                (Some(native), Some(reported)) if native > reported
            )
    }
}

/// Implemented once per platform in the `hal` crate. The core engine only
/// ever talks to a device through this trait, never through raw ioctls.
pub trait BlockDevice {
    fn info(&self) -> &DeviceInfo;

    fn capabilities(&self) -> Result<EraseCapabilities>;

    /// Remove HPA/DCO (ATA) or any equivalent hidden region so the full
    /// physical extent of the drive is addressable before wiping it.
    fn unhide_full_capacity(&mut self) -> Result<()>;

    fn erase(&mut self, method: WipeMethod, progress: &mut dyn FnMut(f32)) -> Result<()>;

    /// Read back a sample of sectors to confirm the erase took effect.
    /// Required for NIST 800-88 Clear; advisory for Purge methods that
    /// are already verified by firmware (e.g. Crypto Erase).
    fn verify(&mut self, method: WipeMethod) -> Result<()>;
}
