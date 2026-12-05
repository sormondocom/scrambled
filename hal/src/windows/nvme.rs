//! NVMe admin commands over Windows' `IOCTL_STORAGE_PROTOCOL_COMMAND`.
//! Struct layout (`STORAGE_PROTOCOL_COMMAND` header + a 64-byte NVMe
//! Submission Queue Entry in `Command`, with PRP1/PRP2 left zero for
//! the driver to fill in from `DataFromDeviceBufferOffset`) and the
//! `STORAGE_PROTOCOL_COMMAND_FLAG_ADAPTER_REQUEST` flag are confirmed
//! against smartmontools' `nvme_storage_protocol_command()` in
//! `os_win32.cpp`, including its exact CDW10 byte offset (40, i.e.
//! `offsetof(NVME_COMMAND, u.GENERAL.CDW10)`). Success/failure is
//! judged the same way smartmontools does: by the ioctl call itself,
//! not `STORAGE_PROTOCOL_COMMAND.ReturnStatus` - even its own authors
//! weren't sure that field is populated.

use std::ffi::c_void;

use scrambled_core::{Result, ScrambledError};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Ioctl::{
    ProtocolTypeNvme, IOCTL_STORAGE_PROTOCOL_COMMAND, STORAGE_PROTOCOL_COMMAND,
    STORAGE_PROTOCOL_COMMAND_FLAG_ADAPTER_REQUEST, STORAGE_PROTOCOL_COMMAND_LENGTH_NVME,
    STORAGE_PROTOCOL_STRUCTURE_VERSION,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const ADMIN_IDENTIFY: u8 = 0x06;
const ADMIN_SANITIZE_NVM: u8 = 0x84;
const CNS_IDENTIFY_CONTROLLER: u32 = 1;

pub const SANACT_START_BLOCK_ERASE: u8 = 2;
pub const SANACT_START_CRYPTO_ERASE: u8 = 4;

/// Byte offset of the SANICAP field in the Identify Controller data
/// structure, per the NVMe base spec (same value used by the Linux
/// backend).
const SANICAP_OFFSET: usize = 328;

/// `STORAGE_PROTOCOL_SPECIFIC_NVME_ADMIN_COMMAND`.
const SPECIFIC_NVME_ADMIN_COMMAND: u32 = 1;

const COMMAND_LEN: usize = STORAGE_PROTOCOL_COMMAND_LENGTH_NVME as usize; // 64
/// Byte offset of CDW10 within the 64-byte NVMe Submission Queue Entry:
/// CDW0 (4) + NSID (4) + reserved/MPTR/PRP1/PRP2 (32) = 40.
const CDW10_OFFSET: usize = 40;

/// Builds and sends one NVMe admin command, transferring `data` from
/// the device if non-empty (e.g. Identify's 4096-byte response;
/// Sanitize passes an empty slice since it has no data phase).
fn send_admin(handle: HANDLE, opcode: u8, nsid: u32, cdw10: u32, data: &mut [u8]) -> Result<()> {
    let command_start = std::mem::offset_of!(STORAGE_PROTOCOL_COMMAND, Command);
    let data_offset = command_start + COMMAND_LEN;
    let total_len = data_offset + data.len();

    let mut buf = vec![0u8; total_len];

    // NVMe Submission Queue Entry, written directly into `Command`'s
    // backing bytes before the header is set up below: CDW0 low byte =
    // opcode, CDW1 = NSID, CDW10 at CDW10_OFFSET.
    buf[command_start] = opcode;
    buf[command_start + 4..command_start + 8].copy_from_slice(&nsid.to_le_bytes());
    buf[command_start + CDW10_OFFSET..command_start + CDW10_OFFSET + 4]
        .copy_from_slice(&cdw10.to_le_bytes());

    // SAFETY: buf is zero-initialized and at least
    // size_of::<STORAGE_PROTOCOL_COMMAND>() bytes (command_start is an
    // offset within that type), so this header fits within it.
    let spc = unsafe { &mut *(buf.as_mut_ptr() as *mut STORAGE_PROTOCOL_COMMAND) };
    spc.Version = STORAGE_PROTOCOL_STRUCTURE_VERSION;
    spc.Length = std::mem::size_of::<STORAGE_PROTOCOL_COMMAND>() as u32;
    spc.ProtocolType = ProtocolTypeNvme;
    spc.Flags = STORAGE_PROTOCOL_COMMAND_FLAG_ADAPTER_REQUEST;
    spc.CommandLength = STORAGE_PROTOCOL_COMMAND_LENGTH_NVME;
    spc.TimeOutValue = 60;
    spc.CommandSpecific = SPECIFIC_NVME_ADMIN_COMMAND;
    if !data.is_empty() {
        spc.DataFromDeviceTransferLength = data.len() as u32;
        spc.DataFromDeviceBufferOffset = data_offset as u32;
    }

    let mut bytes_returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_PROTOCOL_COMMAND,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(ScrambledError::Io(std::io::Error::last_os_error()));
    }

    if !data.is_empty() {
        data.copy_from_slice(&buf[data_offset..data_offset + data.len()]);
    }
    Ok(())
}

pub fn identify_controller(handle: HANDLE) -> Result<[u8; 4096]> {
    let mut data = [0u8; 4096];
    send_admin(
        handle,
        ADMIN_IDENTIFY,
        0,
        CNS_IDENTIFY_CONTROLLER,
        &mut data,
    )?;
    Ok(data)
}

/// (crypto_erase_supported, block_erase_supported, overwrite_supported),
/// decoded from the Identify Controller SANICAP field.
pub fn sanitize_capabilities(id_ctrl: &[u8; 4096]) -> (bool, bool, bool) {
    let sanicap = u32::from_le_bytes([
        id_ctrl[SANICAP_OFFSET],
        id_ctrl[SANICAP_OFFSET + 1],
        id_ctrl[SANICAP_OFFSET + 2],
        id_ctrl[SANICAP_OFFSET + 3],
    ]);
    (sanicap & 1 != 0, sanicap & 2 != 0, sanicap & 4 != 0)
}

pub fn sanitize(handle: HANDLE, sanact: u8) -> Result<()> {
    send_admin(
        handle,
        ADMIN_SANITIZE_NVM,
        0,
        (sanact as u32) & 0x7,
        &mut [],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_id_ctrl(sanicap: u32) -> [u8; 4096] {
        let mut id = [0u8; 4096];
        id[SANICAP_OFFSET..SANICAP_OFFSET + 4].copy_from_slice(&sanicap.to_le_bytes());
        id
    }

    #[test]
    fn decodes_sanicap_bits() {
        let (crypto, block, overwrite) = sanitize_capabilities(&fixture_id_ctrl(0b111));
        assert!(crypto && block && overwrite);

        let (crypto, block, overwrite) = sanitize_capabilities(&fixture_id_ctrl(0));
        assert!(!crypto && !block && !overwrite);
    }
}
