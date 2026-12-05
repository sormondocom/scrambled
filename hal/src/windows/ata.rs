//! ATA commands over Windows' `IOCTL_ATA_PASS_THROUGH`
//! (`ATA_PASS_THROUGH_EX`). Struct layout comes straight from
//! `windows-sys`'s generated bindings (which match `winioctl.h`
//! field-for-field by construction); the `CurrentTaskFile`/
//! `PreviousTaskFile` byte-to-register mapping (and the convention of
//! overlaying the request buffer with the response in one
//! `DeviceIoControl` call) is confirmed against smartmontools'
//! `ata_pass_through_ioctl()` in `os_win32.cpp`, which reinterprets
//! those same 8-byte arrays as the SDK's `IDEREGS` struct. Command
//! sequencing (IDENTIFY, HPA removal, DCO restore, Secure Erase) lives
//! in `crate::ata` and is shared with the Linux backend; this module
//! only implements `AtaTransport` for `ATA_PASS_THROUGH_EX`.

use std::ffi::c_void;

use scrambled_core::{Result, ScrambledError};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::IscsiDisc::{
    ATA_FLAGS_48BIT_COMMAND, ATA_FLAGS_DATA_IN, ATA_FLAGS_DATA_OUT, ATA_PASS_THROUGH_EX,
    IOCTL_ATA_PASS_THROUGH,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::ata::{AtaResult, AtaTaskfile, AtaTransport};

/// `ATA_PASS_THROUGH_EX` plus its data buffer in one allocation, the
/// same layout smartmontools uses (`ATA_PASS_THROUGH_EX_WITH_BUFFERS`):
/// a filler DWORD after the header, then the data. `DataBufferOffset`
/// tells the driver where the data starts within this struct.
#[repr(C)]
struct AtaPassThroughBuffer {
    apt: ATA_PASS_THROUGH_EX,
    _filler: u32,
    data: [u8; 512],
}

/// `CurrentTaskFile`/`PreviousTaskFile` byte index -> ATA register,
/// per the SDK's `IDEREGS` (confirmed in smartmontools' os_win32.cpp).
mod reg {
    pub const FEATURE_OR_ERROR: usize = 0;
    pub const SECTOR_COUNT: usize = 1;
    pub const LBA_LOW: usize = 2;
    pub const LBA_MID: usize = 3;
    pub const LBA_HIGH: usize = 4;
    pub const DEVICE: usize = 5;
    pub const COMMAND_OR_STATUS: usize = 6;
}

pub struct AtaPassThroughTransport(pub HANDLE);

impl AtaTransport for AtaPassThroughTransport {
    fn send(
        &mut self,
        tf: &AtaTaskfile,
        mut data: Option<&mut [u8]>,
        write: bool,
        timeout_ms: u32,
    ) -> Result<AtaResult> {
        let mut buf = AtaPassThroughBuffer {
            apt: unsafe { std::mem::zeroed() },
            _filler: 0,
            data: [0u8; 512],
        };

        buf.apt.Length = std::mem::size_of::<ATA_PASS_THROUGH_EX>() as u16;
        buf.apt.TimeOutValue = timeout_ms / 1000;

        let mut ata_flags: u32 = 0;
        if let Some(d) = data.as_mut() {
            buf.apt.DataTransferLength = 512;
            buf.apt.DataBufferOffset = std::mem::offset_of!(AtaPassThroughBuffer, data);
            if write {
                let n = d.len().min(512);
                buf.data[..n].copy_from_slice(&d[..n]);
                ata_flags |= ATA_FLAGS_DATA_OUT;
            } else {
                ata_flags |= ATA_FLAGS_DATA_IN;
            }
        }
        if tf.lba48 {
            ata_flags |= ATA_FLAGS_48BIT_COMMAND;
        }
        buf.apt.AtaFlags = ata_flags as u16;

        buf.apt.CurrentTaskFile[reg::FEATURE_OR_ERROR] = tf.feature as u8;
        buf.apt.CurrentTaskFile[reg::SECTOR_COUNT] = tf.count as u8;
        buf.apt.CurrentTaskFile[reg::LBA_LOW] = tf.lba as u8;
        buf.apt.CurrentTaskFile[reg::LBA_MID] = (tf.lba >> 8) as u8;
        buf.apt.CurrentTaskFile[reg::LBA_HIGH] = (tf.lba >> 16) as u8;
        buf.apt.CurrentTaskFile[reg::DEVICE] = tf.device;
        buf.apt.CurrentTaskFile[reg::COMMAND_OR_STATUS] = tf.command;
        if tf.lba48 {
            buf.apt.PreviousTaskFile[reg::FEATURE_OR_ERROR] = (tf.feature >> 8) as u8;
            buf.apt.PreviousTaskFile[reg::SECTOR_COUNT] = (tf.count >> 8) as u8;
            buf.apt.PreviousTaskFile[reg::LBA_LOW] = (tf.lba >> 24) as u8;
            buf.apt.PreviousTaskFile[reg::LBA_MID] = (tf.lba >> 32) as u8;
            buf.apt.PreviousTaskFile[reg::LBA_HIGH] = (tf.lba >> 40) as u8;
        }

        let size = std::mem::size_of::<AtaPassThroughBuffer>() as u32;
        let mut bytes_returned = 0u32;
        // Same buffer as both input and output, per smartmontools: the
        // driver overwrites CurrentTaskFile/PreviousTaskFile with the
        // post-command register values and the data area with any
        // data read back, in place.
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                IOCTL_ATA_PASS_THROUGH,
                &mut buf as *mut AtaPassThroughBuffer as *mut c_void,
                size,
                &mut buf as *mut AtaPassThroughBuffer as *mut c_void,
                size,
                &mut bytes_returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(ScrambledError::Io(std::io::Error::last_os_error()));
        }

        if let Some(d) = data.as_mut() {
            if !write {
                let n = d.len().min(512);
                d[..n].copy_from_slice(&buf.data[..n]);
            }
        }

        let mut lba = (buf.apt.CurrentTaskFile[reg::LBA_LOW] as u64)
            | ((buf.apt.CurrentTaskFile[reg::LBA_MID] as u64) << 8)
            | ((buf.apt.CurrentTaskFile[reg::LBA_HIGH] as u64) << 16);
        if tf.lba48 {
            lba |= (buf.apt.PreviousTaskFile[reg::LBA_LOW] as u64) << 24
                | (buf.apt.PreviousTaskFile[reg::LBA_MID] as u64) << 32
                | (buf.apt.PreviousTaskFile[reg::LBA_HIGH] as u64) << 40;
        }

        Ok(AtaResult {
            status: buf.apt.CurrentTaskFile[reg::COMMAND_OR_STATUS],
            error: buf.apt.CurrentTaskFile[reg::FEATURE_OR_ERROR],
            lba,
        })
    }
}
