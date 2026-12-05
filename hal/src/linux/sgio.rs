//! ATA commands over Linux's `SG_IO` ioctl (ATA PASS-THROUGH(16), per
//! SAT-3). Byte layout is taken directly from the kernel's
//! `include/scsi/sg.h` `sg_io_hdr` struct and from hdparm's `sg16()` /
//! `identify.c`, not reconstructed from memory, since getting this wrong
//! on a tool whose whole job is touching raw disks is not a place to
//! guess. Command sequencing (IDENTIFY, HPA removal, DCO restore,
//! Secure Erase) lives in `crate::ata` and is shared with the Windows
//! backend; this module only implements `AtaTransport` for `SG_IO`.

use std::os::unix::io::RawFd;

use scrambled_core::{Result, ScrambledError};

use crate::ata::{AtaResult, AtaTaskfile, AtaTransport};

const SG_IO: libc::c_ulong = 0x2285;

const SG_DXFER_NONE: i32 = -1;
const SG_DXFER_TO_DEV: i32 = -2;
const SG_DXFER_FROM_DEV: i32 = -3;

const SG_CHECK_CONDITION: u8 = 0x02;
const SG_DRIVER_SENSE: u16 = 0x08;

const ATA_16: u8 = 0x85;
const ATA_16_LEN: u8 = 16;
const ATA_LBA48: u8 = 1; // cdb[1] bit 0 ("extend")

const PROTO_NON_DATA: u8 = 3 << 1;
const PROTO_PIO_IN: u8 = 4 << 1;
const PROTO_PIO_OUT: u8 = 5 << 1;

const TLEN_NSECT_SECTORS: u8 = (2) | (1 << 2); // length is in the sector-count field, unit = blocks
const TDIR_FROM_DEV: u8 = 1 << 3;
const CHECK_COND: u8 = 1 << 5;

/// Mirrors the kernel's `sg_io_hdr` (`include/scsi/sg.h`) field-for-field.
#[repr(C)]
struct SgIoHdr {
    interface_id: i32,
    dxfer_direction: i32,
    cmd_len: u8,
    mx_sb_len: u8,
    iovec_count: u16,
    dxfer_len: u32,
    dxferp: *mut libc::c_void,
    cmdp: *mut u8,
    sbp: *mut u8,
    timeout: u32,
    flags: u32,
    pack_id: i32,
    usr_ptr: *mut libc::c_void,
    status: u8,
    masked_status: u8,
    msg_status: u8,
    sb_len_wr: u8,
    host_status: u16,
    driver_status: u16,
    resid: i32,
    duration: u32,
    info: u32,
}

/// Build the 16-byte CDB for ATA PASS-THROUGH(16). `direction` is `None`
/// for non-data commands, `Some(false)` for PIO data-in (e.g. IDENTIFY),
/// `Some(true)` for PIO data-out (e.g. SECURITY ERASE UNIT's payload).
/// Field offsets match hdparm's `sg16()` exactly.
pub fn build_ata16_cdb(tf: &AtaTaskfile, direction: Option<bool>) -> [u8; 16] {
    let mut cdb = [0u8; 16];
    cdb[0] = ATA_16;
    cdb[1] = match direction {
        None => PROTO_NON_DATA,
        Some(false) => PROTO_PIO_IN,
        Some(true) => PROTO_PIO_OUT,
    };
    cdb[2] = match direction {
        None => CHECK_COND,
        Some(false) => TLEN_NSECT_SECTORS | TDIR_FROM_DEV,
        Some(true) => TLEN_NSECT_SECTORS,
    };
    cdb[4] = tf.feature as u8;
    cdb[6] = tf.count as u8;
    cdb[8] = tf.lba as u8;
    cdb[10] = (tf.lba >> 8) as u8;
    cdb[12] = (tf.lba >> 16) as u8;
    cdb[13] = tf.device;
    cdb[14] = tf.command;
    if tf.lba48 {
        cdb[1] |= ATA_LBA48;
        cdb[3] = (tf.feature >> 8) as u8;
        cdb[5] = (tf.count >> 8) as u8;
        cdb[7] = (tf.lba >> 24) as u8;
        cdb[9] = (tf.lba >> 32) as u8;
        cdb[11] = (tf.lba >> 40) as u8;
    }
    cdb
}

pub struct SgIoTransport(pub RawFd);

impl AtaTransport for SgIoTransport {
    /// Send one ATA command via `SG_IO`. `data` is `Some(buf)` for
    /// commands that transfer a data block (`write` selects the
    /// direction); `None` for register-only commands.
    fn send(
        &mut self,
        tf: &AtaTaskfile,
        data: Option<&mut [u8]>,
        write: bool,
        timeout_ms: u32,
    ) -> Result<AtaResult> {
        let direction = data.as_ref().map(|_| write);
        let mut cdb = build_ata16_cdb(tf, direction);
        let mut sense = [0u8; 32];

        let (dxfer_direction, dxferp, dxfer_len): (i32, *mut libc::c_void, u32) = match data {
            None => (SG_DXFER_NONE, std::ptr::null_mut(), 0),
            Some(buf) => {
                let dir = if write {
                    SG_DXFER_TO_DEV
                } else {
                    SG_DXFER_FROM_DEV
                };
                (dir, buf.as_mut_ptr() as *mut libc::c_void, buf.len() as u32)
            }
        };

        let mut hdr = SgIoHdr {
            interface_id: b'S' as i32,
            dxfer_direction,
            cmd_len: ATA_16_LEN,
            mx_sb_len: sense.len() as u8,
            iovec_count: 0,
            dxfer_len,
            dxferp,
            cmdp: cdb.as_mut_ptr(),
            sbp: sense.as_mut_ptr(),
            timeout: timeout_ms,
            flags: 0,
            pack_id: 0,
            usr_ptr: std::ptr::null_mut(),
            status: 0,
            masked_status: 0,
            msg_status: 0,
            sb_len_wr: 0,
            host_status: 0,
            driver_status: 0,
            resid: 0,
            duration: 0,
            info: 0,
        };

        let rc = unsafe { libc::ioctl(self.0, SG_IO as _, &mut hdr as *mut SgIoHdr) };
        if rc != 0 {
            return Err(ScrambledError::Io(std::io::Error::last_os_error()));
        }
        if hdr.status != 0 && hdr.status != SG_CHECK_CONDITION {
            return Err(ScrambledError::Unsupported(format!(
                "ATA command 0x{:02x}: bad SCSI status 0x{:02x}",
                tf.command, hdr.status
            )));
        }
        if hdr.host_status != 0 {
            return Err(ScrambledError::Unsupported(format!(
                "ATA command 0x{:02x}: bad host status 0x{:04x}",
                tf.command, hdr.host_status
            )));
        }
        if hdr.driver_status != 0 && hdr.driver_status != SG_DRIVER_SENSE {
            return Err(ScrambledError::Unsupported(format!(
                "ATA command 0x{:02x}: bad driver status 0x{:04x}",
                tf.command, hdr.driver_status
            )));
        }

        let mut result = AtaResult::default();
        if hdr.driver_status == SG_DRIVER_SENSE
            && sense[0] == 0x72
            && sense[7] >= 14
            && sense[8] == 0x09
        {
            // ATA Return Descriptor, SAT-3 §12.2.2 — same layout hdparm's
            // sg16() decodes after the ioctl call.
            let desc = &sense[8..];
            let is_lba48 = desc[2] & 1 != 0;
            result.error = desc[3];
            result.status = desc[13];
            let mut lba = (desc[7] as u64) | ((desc[9] as u64) << 8) | ((desc[11] as u64) << 16);
            if is_lba48 {
                lba |= (desc[6] as u64) << 24 | (desc[8] as u64) << 32 | (desc[10] as u64) << 40;
            }
            result.lba = lba;
        }

        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ata::{
        OP_IDENTIFY, OP_READ_NATIVE_MAX_EXT, OP_SECURITY_ERASE_PREPARE, OP_SECURITY_ERASE_UNIT,
        USING_LBA,
    };

    #[test]
    fn identify_cdb_matches_hdparm_layout() {
        let tf = AtaTaskfile {
            count: 1,
            device: USING_LBA,
            command: OP_IDENTIFY,
            ..Default::default()
        };
        let cdb = build_ata16_cdb(&tf, Some(false));
        assert_eq!(cdb[0], 0x85); // SG_ATA_16
        assert_eq!(cdb[1], PROTO_PIO_IN);
        assert_eq!(cdb[2], TLEN_NSECT_SECTORS | TDIR_FROM_DEV);
        assert_eq!(cdb[6], 1); // sector count
        assert_eq!(cdb[13], USING_LBA);
        assert_eq!(cdb[14], 0xec);
    }

    #[test]
    fn security_erase_unit_cdb_is_non_lba48_pio_out() {
        let tf = AtaTaskfile {
            device: USING_LBA,
            command: OP_SECURITY_ERASE_UNIT,
            ..Default::default()
        };
        let cdb = build_ata16_cdb(&tf, Some(true));
        assert_eq!(cdb[1], PROTO_PIO_OUT);
        assert_eq!(cdb[2], TLEN_NSECT_SECTORS);
        assert_eq!(cdb[14], 0xf4);
    }

    #[test]
    fn non_data_command_requests_check_condition() {
        let tf = AtaTaskfile {
            device: USING_LBA,
            command: OP_SECURITY_ERASE_PREPARE,
            ..Default::default()
        };
        let cdb = build_ata16_cdb(&tf, None);
        assert_eq!(cdb[1], PROTO_NON_DATA);
        assert_eq!(cdb[2], CHECK_COND);
    }

    #[test]
    fn lba48_sets_extend_bit_and_high_order_bytes() {
        let tf = AtaTaskfile {
            lba: 0x0a0b0c0d0e0f,
            device: USING_LBA,
            command: OP_READ_NATIVE_MAX_EXT,
            lba48: true,
            ..Default::default()
        };
        let cdb = build_ata16_cdb(&tf, None);
        assert_eq!(cdb[1] & ATA_LBA48, ATA_LBA48);
        assert_eq!(cdb[8], 0x0f);
        assert_eq!(cdb[10], 0x0e);
        assert_eq!(cdb[12], 0x0d);
        assert_eq!(cdb[7], 0x0c);
        assert_eq!(cdb[9], 0x0b);
        assert_eq!(cdb[11], 0x0a);
    }

    #[test]
    fn dco_restore_cdb_is_non_data_with_restore_feature() {
        let tf = AtaTaskfile {
            feature: crate::ata::DCO_FEATURE_RESTORE,
            device: USING_LBA,
            command: crate::ata::OP_DCO,
            ..Default::default()
        };
        let cdb = build_ata16_cdb(&tf, None);
        assert_eq!(cdb[3], 0); // feature high byte
        assert_eq!(cdb[4], 0xc0); // feature low byte = RESTORE
        assert_eq!(cdb[14], crate::ata::OP_DCO);
    }
}
