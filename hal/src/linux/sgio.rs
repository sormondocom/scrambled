//! ATA commands over Linux's `SG_IO` ioctl (ATA PASS-THROUGH(16), per
//! SAT-3). Byte layout is taken directly from the kernel's
//! `include/scsi/sg.h` `sg_io_hdr` struct and from hdparm's `sg16()` /
//! `identify.c`, not reconstructed from memory, since getting this wrong
//! on a tool whose whole job is touching raw disks is not a place to
//! guess.

use std::os::unix::io::RawFd;

use scrambled_core::{EraseCapabilities, Result, ScrambledError};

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

const USING_LBA: u8 = 1 << 6; // ATA device/head register bit for LBA mode

pub const OP_IDENTIFY: u8 = 0xec;
pub const OP_READ_NATIVE_MAX: u8 = 0xf8;
pub const OP_READ_NATIVE_MAX_EXT: u8 = 0x27;
pub const OP_SET_MAX: u8 = 0xf9;
pub const OP_SET_MAX_EXT: u8 = 0x37;
pub const OP_SECURITY_SET_PASS: u8 = 0xf1;
pub const OP_SECURITY_ERASE_PREPARE: u8 = 0xf3;
pub const OP_SECURITY_ERASE_UNIT: u8 = 0xf4;

/// Device Configuration Overlay - command byte is always this; the
/// actual sub-operation goes in the Feature register (see
/// `DCO_FEATURE_*`), per hdparm's `--dco-*` handling.
pub const OP_DCO: u8 = 0xb1;
const DCO_FEATURE_RESTORE: u16 = 0xc0;

const ATA_STAT_ERR: u8 = 1 << 0;
const ATA_STAT_DRQ: u8 = 1 << 3;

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

#[derive(Default, Clone, Copy)]
pub struct AtaTaskfile {
    pub feature: u16,
    pub count: u16,
    pub lba: u64,
    pub device: u8,
    pub command: u8,
    pub lba48: bool,
}

/// What the device's taskfile registers held after the command completed.
/// Only meaningfully populated for non-data commands, which request the
/// ATA Return Descriptor via `CHECK_CONDITION` (see [`build_ata16_cdb`]).
#[derive(Default, Debug, Clone, Copy)]
pub struct AtaResult {
    pub status: u8,
    pub error: u8,
    pub lba: u64,
    pub count: u16,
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

/// Send one ATA command via `SG_IO`. `data` is `Some(buf)` for commands
/// that transfer a data block (`write` selects the direction); `None`
/// for register-only commands.
pub fn send_ata16(
    fd: RawFd,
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

    let rc = unsafe { libc::ioctl(fd, SG_IO as _, &mut hdr as *mut SgIoHdr) };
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
        let mut count = desc[5] as u16;
        if is_lba48 {
            lba |= (desc[6] as u64) << 24 | (desc[8] as u64) << 32 | (desc[10] as u64) << 40;
            count |= (desc[4] as u16) << 8;
        }
        result.lba = lba;
        result.count = count;
    }

    if result.status & (ATA_STAT_ERR | ATA_STAT_DRQ) != 0 {
        return Err(ScrambledError::Unsupported(format!(
            "ATA command 0x{:02x} reported error: status=0x{:02x} error=0x{:02x}",
            tf.command, result.status, result.error
        )));
    }

    Ok(result)
}

const DEFAULT_TIMEOUT_MS: u32 = 15_000;
/// SECURITY ERASE UNIT can legitimately run for hours on spinning disks;
/// IDENTIFY words 89/90 report an estimate but a flat generous ceiling is
/// simpler and still correct.
const ERASE_TIMEOUT_MS: u32 = 24 * 60 * 60 * 1000;

pub fn identify_device(fd: RawFd) -> Result<[u8; 512]> {
    let mut buf = [0u8; 512];
    let tf = AtaTaskfile {
        count: 1,
        device: USING_LBA,
        command: OP_IDENTIFY,
        ..Default::default()
    };
    send_ata16(fd, &tf, Some(&mut buf), false, DEFAULT_TIMEOUT_MS)?;
    Ok(buf)
}

fn word(id: &[u8; 512], n: usize) -> u16 {
    u16::from_le_bytes([id[n * 2], id[n * 2 + 1]])
}

/// Pure parse of an IDENTIFY DEVICE data block into the capabilities we
/// care about. Kept separate from the ioctl call so it can be unit
/// tested against a fixture buffer without touching real hardware.
pub fn parse_identify_capabilities(id: &[u8; 512]) -> EraseCapabilities {
    let w82 = word(id, 82);
    let w83 = word(id, 83);
    let w128 = word(id, 128);

    let has_hpa = w82 & (1 << 10) != 0;
    let has_dco = w83 & (1 << 11) != 0;
    let lba48 = supports_lba48(id);

    let supports_security = w128 & 1 != 0;
    let enhanced_erase = w128 & (1 << 5) != 0;

    let reported_max_sectors = Some(if lba48 {
        (word(id, 100) as u64)
            | ((word(id, 101) as u64) << 16)
            | ((word(id, 102) as u64) << 32)
            | ((word(id, 103) as u64) << 48)
    } else {
        (word(id, 60) as u64) | ((word(id, 61) as u64) << 16)
    });

    EraseCapabilities {
        supports_ata_secure_erase: supports_security,
        supports_ata_secure_erase_enhanced: enhanced_erase,
        supports_nvme_sanitize: false,
        supports_nvme_crypto_erase: false,
        supports_sata_security_feature_set: supports_security,
        has_hpa,
        has_dco,
        // Native max address requires a separate READ NATIVE MAX ADDRESS
        // command (see `read_native_max_address`), not IDENTIFY data.
        native_max_sectors: None,
        reported_max_sectors,
    }
}

pub fn supports_lba48(id: &[u8; 512]) -> bool {
    word(id, 83) & (1 << 10) != 0
}

pub fn is_security_frozen(id: &[u8; 512]) -> bool {
    word(id, 128) & (1 << 3) != 0
}

pub fn read_native_max_address(fd: RawFd, lba48: bool) -> Result<u64> {
    let tf = AtaTaskfile {
        device: USING_LBA,
        command: if lba48 {
            OP_READ_NATIVE_MAX_EXT
        } else {
            OP_READ_NATIVE_MAX
        },
        lba48,
        ..Default::default()
    };
    let result = send_ata16(fd, &tf, None, false, DEFAULT_TIMEOUT_MS)?;
    Ok(result.lba)
}

/// Removes HPA by setting the max address back to the native max.
/// Non-volatile (count = 0) so the full capacity stays visible across
/// power cycles, which is what you want before a wipe.
pub fn set_max_address(fd: RawFd, lba48: bool, native_max_lba: u64) -> Result<()> {
    let tf = AtaTaskfile {
        lba: native_max_lba,
        device: USING_LBA,
        command: if lba48 { OP_SET_MAX_EXT } else { OP_SET_MAX },
        lba48,
        ..Default::default()
    };
    send_ata16(fd, &tf, None, true, DEFAULT_TIMEOUT_MS)?;
    Ok(())
}

/// Resets the Device Configuration Overlay to its factory-default state,
/// removing any overlay-imposed capacity/feature restriction. This is a
/// bigger hammer than HPA removal - per the ATA spec (and hdparm's own
/// `--dco-restore` confirmation prompt) it can also reset other
/// negotiated features, not just capacity - but that's acceptable
/// immediately before a full wipe, which is the only time this tool
/// calls it.
pub fn dco_restore(fd: RawFd) -> Result<()> {
    let tf = AtaTaskfile {
        feature: DCO_FEATURE_RESTORE,
        device: USING_LBA,
        command: OP_DCO,
        ..Default::default()
    };
    send_ata16(fd, &tf, None, false, DEFAULT_TIMEOUT_MS)?;
    Ok(())
}

/// 512-byte SECURITY SET PASSWORD data block with an empty *user*
/// password. ATA SECURITY ERASE UNIT requires a password to have been
/// set first; an all-zero user password is the common default used by
/// tools like hdparm when the caller doesn't want to manage a real one.
fn security_set_pass_empty_user(fd: RawFd) -> Result<()> {
    let mut data = [0u8; 512];
    // Word 17: Master Password Revision Code, default 0xFFFE.
    data[34] = 0xFE;
    data[35] = 0xFF;
    let tf = AtaTaskfile {
        device: USING_LBA,
        command: OP_SECURITY_SET_PASS,
        ..Default::default()
    };
    send_ata16(fd, &tf, Some(&mut data), true, DEFAULT_TIMEOUT_MS)?;
    Ok(())
}

fn security_erase_prepare(fd: RawFd) -> Result<()> {
    let tf = AtaTaskfile {
        device: USING_LBA,
        command: OP_SECURITY_ERASE_PREPARE,
        ..Default::default()
    };
    send_ata16(fd, &tf, None, false, DEFAULT_TIMEOUT_MS)?;
    Ok(())
}

/// Full ATA Secure Erase sequence: SET PASSWORD, ERASE PREPARE, ERASE
/// UNIT must be issued back-to-back per the ATA spec (no other command
/// in between). Caller is responsible for checking the drive isn't
/// frozen first — see [`is_security_frozen`].
pub fn ata_secure_erase(fd: RawFd, enhanced: bool) -> Result<()> {
    security_set_pass_empty_user(fd)?;
    security_erase_prepare(fd)?;

    let mut data = [0u8; 512];
    let control: u16 = if enhanced { 0b10 } else { 0b00 };
    data[0] = control as u8;
    data[1] = (control >> 8) as u8;
    let tf = AtaTaskfile {
        device: USING_LBA,
        command: OP_SECURITY_ERASE_UNIT,
        ..Default::default()
    };
    send_ata16(fd, &tf, Some(&mut data), true, ERASE_TIMEOUT_MS)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn fixture_identify(word82: u16, word83: u16, word128: u16) -> [u8; 512] {
        let mut id = [0u8; 512];
        id[82 * 2..82 * 2 + 2].copy_from_slice(&word82.to_le_bytes());
        id[83 * 2..83 * 2 + 2].copy_from_slice(&word83.to_le_bytes());
        id[128 * 2..128 * 2 + 2].copy_from_slice(&word128.to_le_bytes());
        id
    }

    #[test]
    fn parses_hpa_dco_and_security_bits() {
        let id = fixture_identify(1 << 10, 1 << 11, 0b10_0001);
        let caps = parse_identify_capabilities(&id);
        assert!(caps.has_hpa);
        assert!(caps.has_dco);
        assert!(caps.supports_ata_secure_erase);
        assert!(caps.supports_ata_secure_erase_enhanced);
    }

    #[test]
    fn reports_no_hpa_dco_when_bits_clear() {
        let id = fixture_identify(0, 0, 0);
        let caps = parse_identify_capabilities(&id);
        assert!(!caps.has_hpa);
        assert!(!caps.has_dco);
        assert!(!caps.supports_ata_secure_erase);
    }

    #[test]
    fn frozen_bit_is_detected() {
        let id = fixture_identify(0, 0, 1 << 3);
        assert!(is_security_frozen(&id));
    }

    #[test]
    fn dco_restore_cdb_is_non_data_with_restore_feature() {
        let tf = AtaTaskfile {
            feature: DCO_FEATURE_RESTORE,
            device: USING_LBA,
            command: OP_DCO,
            ..Default::default()
        };
        let cdb = build_ata16_cdb(&tf, None);
        assert_eq!(cdb[3], 0); // feature high byte
        assert_eq!(cdb[4], 0xc0); // feature low byte = RESTORE
        assert_eq!(cdb[14], OP_DCO);
    }
}
