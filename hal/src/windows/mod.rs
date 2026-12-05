//! Windows backend. Device enumeration via `IOCTL_STORAGE_QUERY_PROPERTY`;
//! software overwrite passes work on any block device via plain file
//! I/O; firmware-level Purge (ATA Secure Erase, NVMe Sanitize/Crypto
//! Erase) and HPA/DCO removal go through `IOCTL_ATA_PASS_THROUGH` /
//! `IOCTL_STORAGE_PROTOCOL_COMMAND`. The whole backend needs to run
//! elevated - confirmed against real hardware, opening a
//! `\\.\PhysicalDriveN` handle fails with "Access is denied" for a
//! non-admin process even for a read-only query, not just for writes.

mod ata;
mod enumerate;
mod ioctl;
mod nvme;

use std::fs::OpenOptions;
use std::io::Read;
use std::os::windows::io::AsRawHandle;

use scrambled_core::{
    BlockDevice, DeviceInfo, DeviceKind, EraseCapabilities, Result, ScrambledError, WipeMethod,
};
use windows_sys::Win32::Foundation::HANDLE;

use crate::ata as ata_common;
use crate::overwrite;
use ata::AtaPassThroughTransport;

pub fn enumerate_devices() -> Result<Vec<DeviceInfo>> {
    enumerate::enumerate_devices()
}

pub struct WindowsDevice {
    info: DeviceInfo,
    last_pass: Option<overwrite::Pattern>,
}

/// Lets platform-agnostic callers (the CLI, the TUI) say
/// `platform::Device::open(info)` without caring which concrete type
/// backs it on this OS.
pub type Device = WindowsDevice;

impl WindowsDevice {
    pub fn open(info: DeviceInfo) -> Self {
        Self {
            info,
            last_pass: None,
        }
    }

    fn require_kind(&self, kinds: &[DeviceKind], what: &str) -> Result<()> {
        if kinds.contains(&self.info.kind) {
            Ok(())
        } else {
            Err(ScrambledError::Unsupported(format!(
                "{what} requires one of {kinds:?}, but {} is {:?}",
                self.info.path, self.info.kind
            )))
        }
    }

    fn ata_secure_erase(&self, enhanced: bool) -> Result<()> {
        self.require_kind(&[DeviceKind::Hdd, DeviceKind::SataSsd], "ATA Secure Erase")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.info.path)?;
        let mut transport = AtaPassThroughTransport(file.as_raw_handle() as HANDLE);

        let id = ata_common::identify_device(&mut transport)?;
        let caps = ata_common::parse_identify_capabilities(&id);
        if !caps.supports_ata_secure_erase {
            return Err(ScrambledError::Unsupported(
                "drive does not report ATA Security feature set support".into(),
            ));
        }
        if ata_common::is_security_frozen(&id) {
            return Err(ScrambledError::Unsupported(
                "ATA security feature set is frozen; power-cycle the drive before retrying".into(),
            ));
        }
        if enhanced && !caps.supports_ata_secure_erase_enhanced {
            return Err(ScrambledError::Unsupported(
                "drive does not support enhanced erase".into(),
            ));
        }

        ata_common::ata_secure_erase(&mut transport, enhanced)
    }

    fn nvme_sanitize(&self, sanact: u8) -> Result<()> {
        self.require_kind(&[DeviceKind::NvmeSsd], "Sanitize")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.info.path)?;
        nvme::sanitize(file.as_raw_handle() as HANDLE, sanact)
    }
}

impl BlockDevice for WindowsDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> Result<EraseCapabilities> {
        let file = OpenOptions::new().read(true).open(&self.info.path)?;
        let handle = file.as_raw_handle() as HANDLE;
        match self.info.kind {
            DeviceKind::NvmeSsd => {
                let id = nvme::identify_controller(handle)?;
                let (crypto, block, overwrite_cap) = nvme::sanitize_capabilities(&id);
                Ok(EraseCapabilities {
                    supports_nvme_sanitize: block || overwrite_cap,
                    supports_nvme_crypto_erase: crypto,
                    ..Default::default()
                })
            }
            DeviceKind::Hdd | DeviceKind::SataSsd => {
                let id = ata_common::identify_device(&mut AtaPassThroughTransport(handle))?;
                Ok(ata_common::parse_identify_capabilities(&id))
            }
            DeviceKind::Unknown => Err(ScrambledError::Unsupported(
                "unrecognized device kind; cannot query erase capabilities".into(),
            )),
        }
    }

    fn unhide_full_capacity(&mut self) -> Result<()> {
        match self.info.kind {
            // NVMe has no HPA/DCO concept - nothing to do.
            DeviceKind::NvmeSsd => Ok(()),
            DeviceKind::Hdd | DeviceKind::SataSsd => {
                let file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&self.info.path)?;
                let mut transport = AtaPassThroughTransport(file.as_raw_handle() as HANDLE);
                let id = ata_common::identify_device(&mut transport)?;
                let caps = ata_common::parse_identify_capabilities(&id);

                // DCO RESTORE is a bigger hammer than HPA removal, so do
                // it first and re-read IDENTIFY afterward - see the
                // Linux backend for the full rationale (identical here).
                let (id, caps) = if caps.has_dco {
                    ata_common::dco_restore(&mut transport)?;
                    let id = ata_common::identify_device(&mut transport)?;
                    let caps = ata_common::parse_identify_capabilities(&id);
                    (id, caps)
                } else {
                    (id, caps)
                };

                if !caps.has_hpa {
                    return Ok(());
                }
                let lba48 = ata_common::supports_lba48(&id);
                let native_max = ata_common::read_native_max_address(&mut transport, lba48)?;
                ata_common::set_max_address(&mut transport, lba48, native_max)
            }
            DeviceKind::Unknown => Err(ScrambledError::Unsupported(
                "unrecognized device kind".into(),
            )),
        }
    }

    fn erase(&mut self, method: WipeMethod, progress: &mut dyn FnMut(f32)) -> Result<()> {
        match &method {
            WipeMethod::AtaSecureErase { enhanced } => {
                self.ata_secure_erase(*enhanced)?;
                self.last_pass = None;
                Ok(())
            }
            WipeMethod::NvmeSanitize => {
                self.nvme_sanitize(nvme::SANACT_START_BLOCK_ERASE)?;
                self.last_pass = None;
                Ok(())
            }
            WipeMethod::CryptoErase => match self.info.kind {
                DeviceKind::NvmeSsd => {
                    self.nvme_sanitize(nvme::SANACT_START_CRYPTO_ERASE)?;
                    self.last_pass = None;
                    Ok(())
                }
                _ => Err(ScrambledError::Unsupported(
                    "crypto erase is only implemented for NVMe in this backend".into(),
                )),
            },
            _ => {
                let seed = random_seed()?;
                let passes = overwrite::passes_for(&method, seed)?;
                let mut file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&self.info.path)?;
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
            | WipeMethod::CryptoErase => {
                // Firmware-level Purge is self-attested by the device;
                // see the Linux backend for the full rationale.
                let mut file = OpenOptions::new().read(true).open(&self.info.path)?;
                let mut buf = [0u8; 512];
                file.read_exact(&mut buf)?;
                Ok(())
            }
            _ => {
                let pattern = self.last_pass.clone().ok_or_else(|| {
                    ScrambledError::Unsupported("no overwrite pass recorded to verify".into())
                })?;
                let mut file = OpenOptions::new().read(true).open(&self.info.path)?;
                overwrite::verify(&mut file, self.info.size_bytes, &pattern)
            }
        }
    }
}

fn random_seed() -> Result<u64> {
    // No /dev/urandom on Windows; getrandom-style syscalls would need
    // another crate dependency just for 8 bytes, so a time-derived seed
    // is good enough here - this feeds a non-cryptographic wipe pattern
    // generator (see hal::overwrite), not a security-sensitive key.
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    Ok(nanos ^ (std::process::id() as u64).wrapping_mul(0x9E3779B97F4A7C15))
}
