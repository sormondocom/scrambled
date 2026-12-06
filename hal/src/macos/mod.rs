//! macOS backend. Device enumeration and the boot-disk check go
//! through `diskutil -plist` (see `diskutil.rs`); software overwrite
//! passes work on the raw device node (`/dev/rdiskN`) via plain file
//! I/O, same as Linux/Windows. There is no firmware-level Purge path
//! here: System Integrity Protection blocks raw ATA/NVMe passthrough,
//! and the one thing that could have stood in for it - `diskutil
//! secureErase` - was deprecated in Catalina ("no longer considered
//! safe", per Apple's own man page) and removed entirely in Ventura.
//! That's a real capability gap worth surfacing honestly rather than
//! quietly degrading to a weaker method under the same name.

mod diskutil;

use std::fs::OpenOptions;
use std::io::Read;

use scrambled_core::{
    BlockDevice, DeviceInfo, EraseCapabilities, Result, ScrambledError, WipeMethod,
};

use crate::overwrite;

pub fn enumerate_devices() -> Result<Vec<DeviceInfo>> {
    diskutil::enumerate_devices()
}

pub struct MacOsDevice {
    info: DeviceInfo,
    last_pass: Option<overwrite::Pattern>,
}

/// Lets platform-agnostic callers say `platform::Device::open(info)`
/// without caring which concrete type backs it on this OS.
pub type Device = MacOsDevice;

impl MacOsDevice {
    pub fn open(info: DeviceInfo) -> Self {
        Self {
            info,
            last_pass: None,
        }
    }

    fn raw_path(&self) -> String {
        diskutil::raw_device_path(&self.info.path)
    }
}

const NO_FIRMWARE_PURGE: &str = "firmware-level Purge isn't available on macOS: System \
    Integrity Protection blocks raw ATA/NVMe passthrough, and diskutil's old secureErase verb \
    (which this backend could otherwise have wrapped) was deprecated in Catalina and removed in \
    Ventura - software overwrite is the erase path available here";

impl BlockDevice for MacOsDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> Result<EraseCapabilities> {
        // No firmware passthrough on this backend, for any device kind
        // - an all-false/empty EraseCapabilities (not an error) so
        // callers like the TUI's "offer a firmware method only if every
        // selected device supports it" logic naturally excludes macOS
        // devices rather than treating the query itself as having failed.
        Ok(EraseCapabilities::default())
    }

    fn unhide_full_capacity(&mut self) -> Result<()> {
        // No HPA/DCO equivalent exposed on macOS - nothing to do.
        Ok(())
    }

    fn erase(&mut self, method: WipeMethod, progress: &mut dyn FnMut(f32)) -> Result<()> {
        match &method {
            WipeMethod::AtaSecureErase { .. }
            | WipeMethod::NvmeSanitize
            | WipeMethod::CryptoErase => Err(ScrambledError::Unsupported(NO_FIRMWARE_PURGE.into())),
            _ => {
                let seed = random_seed()?;
                let passes = overwrite::passes_for(&method, seed)?;
                let mut file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(self.raw_path())?;
                overwrite::run(&mut file, self.info.size_bytes, &passes, progress)?;
                self.last_pass = passes.last().cloned();
                Ok(())
            }
        }
    }

    fn verify(&mut self, method: WipeMethod) -> Result<()> {
        match &method {
            WipeMethod::AtaSecureErase { .. }
            | WipeMethod::NvmeSanitize
            | WipeMethod::CryptoErase => Err(ScrambledError::Unsupported(NO_FIRMWARE_PURGE.into())),
            _ => {
                let pattern = self.last_pass.clone().ok_or_else(|| {
                    ScrambledError::Unsupported("no overwrite pass recorded to verify".into())
                })?;
                let mut file = OpenOptions::new().read(true).open(self.raw_path())?;
                overwrite::verify(&mut file, self.info.size_bytes, &pattern)
            }
        }
    }
}

fn random_seed() -> Result<u64> {
    let mut buf = [0u8; 8];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    Ok(u64::from_le_bytes(buf))
}
