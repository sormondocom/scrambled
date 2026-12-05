//! NVMe admin commands via the `NVME_IOCTL_ADMIN_CMD` ioctl. Struct
//! layout and constants come from the Linux kernel's
//! `include/uapi/linux/nvme_ioctl.h` and from libnvme's
//! `src/nvme/types.h` / `ioctl.h` (fetched and cross-checked rather than
//! recalled from memory — see the project history for the exact byte
//! offsets confirmed).

use std::os::unix::io::RawFd;

use scrambled_core::Result;
use scrambled_core::ScrambledError;

/// Mirrors `struct nvme_passthru_cmd` exactly (72 bytes).
#[repr(C)]
#[derive(Default)]
struct NvmePassthruCmd {
    opcode: u8,
    flags: u8,
    rsvd1: u16,
    nsid: u32,
    cdw2: u32,
    cdw3: u32,
    metadata: u64,
    addr: u64,
    metadata_len: u32,
    data_len: u32,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
    cdw13: u32,
    cdw14: u32,
    cdw15: u32,
    timeout_ms: u32,
    result: u32,
}

/// `_IOWR('N', 0x41, struct nvme_passthru_cmd)`.
const NVME_IOCTL_ADMIN_CMD: libc::c_ulong = 0xC048_4E41;

const ADMIN_IDENTIFY: u8 = 0x06;
const ADMIN_SANITIZE_NVM: u8 = 0x84;

const CNS_IDENTIFY_CONTROLLER: u32 = 1;

pub const SANACT_START_BLOCK_ERASE: u8 = 2;
pub const SANACT_START_CRYPTO_ERASE: u8 = 4;

/// Byte offset of the SANICAP field in the Identify Controller data
/// structure, per the NVMe base spec.
const SANICAP_OFFSET: usize = 328;

const DEFAULT_TIMEOUT_MS: u32 = 15_000;
/// Sanitize can legitimately run for a long time on large media.
const SANITIZE_TIMEOUT_MS: u32 = 24 * 60 * 60 * 1000;

fn send_admin(fd: RawFd, mut cmd: NvmePassthruCmd) -> Result<u32> {
    let rc = unsafe {
        libc::ioctl(
            fd,
            NVME_IOCTL_ADMIN_CMD as _,
            &mut cmd as *mut NvmePassthruCmd,
        )
    };
    if rc < 0 {
        return Err(ScrambledError::Io(std::io::Error::last_os_error()));
    }
    Ok(cmd.result)
}

pub fn identify_controller(fd: RawFd) -> Result<[u8; 4096]> {
    let mut data = [0u8; 4096];
    let cmd = NvmePassthruCmd {
        opcode: ADMIN_IDENTIFY,
        addr: data.as_mut_ptr() as u64,
        data_len: data.len() as u32,
        cdw10: CNS_IDENTIFY_CONTROLLER,
        timeout_ms: DEFAULT_TIMEOUT_MS,
        ..Default::default()
    };
    send_admin(fd, cmd)?;
    Ok(data)
}

/// (crypto_erase_supported, block_erase_supported, overwrite_supported),
/// decoded from the Identify Controller SANICAP field. Pure so it can be
/// unit tested against a fixture buffer.
pub fn sanitize_capabilities(id_ctrl: &[u8; 4096]) -> (bool, bool, bool) {
    let sanicap = u32::from_le_bytes([
        id_ctrl[SANICAP_OFFSET],
        id_ctrl[SANICAP_OFFSET + 1],
        id_ctrl[SANICAP_OFFSET + 2],
        id_ctrl[SANICAP_OFFSET + 3],
    ]);
    (sanicap & 1 != 0, sanicap & 2 != 0, sanicap & 4 != 0)
}

/// Build the Sanitize command's CDW10 field. AUSE/OWPASS/OIPBP/NODAS are
/// left at zero since we only ever drive the simple
/// Block-Erase/Crypto-Erase actions today; see libnvme's
/// `NVME_SANITIZE_CDW10_*` shifts for the full bit layout if those are
/// ever needed.
fn sanitize_cdw10(sanact: u8) -> u32 {
    (sanact as u32) & 0x7
}

pub fn sanitize(fd: RawFd, sanact: u8) -> Result<()> {
    let cmd = NvmePassthruCmd {
        opcode: ADMIN_SANITIZE_NVM,
        cdw10: sanitize_cdw10(sanact),
        timeout_ms: SANITIZE_TIMEOUT_MS,
        ..Default::default()
    };
    send_admin(fd, cmd)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_cdw10_carries_only_sanact_bits() {
        assert_eq!(sanitize_cdw10(SANACT_START_BLOCK_ERASE), 2);
        assert_eq!(sanitize_cdw10(SANACT_START_CRYPTO_ERASE), 4);
    }

    fn fixture_id_ctrl(sanicap: u32) -> [u8; 4096] {
        let mut id = [0u8; 4096];
        id[SANICAP_OFFSET..SANICAP_OFFSET + 4].copy_from_slice(&sanicap.to_le_bytes());
        id
    }

    #[test]
    fn decodes_sanicap_bits() {
        let (crypto, block, overwrite) = sanitize_capabilities(&fixture_id_ctrl(0b111));
        assert!(crypto && block && overwrite);

        let (crypto, block, overwrite) = sanitize_capabilities(&fixture_id_ctrl(0b010));
        assert!(!crypto && block && !overwrite);

        let (crypto, block, overwrite) = sanitize_capabilities(&fixture_id_ctrl(0));
        assert!(!crypto && !block && !overwrite);
    }
}
