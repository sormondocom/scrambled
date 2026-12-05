//! ATA command set shared by every backend. The *sequence* of commands
//! for IDENTIFY, HPA removal, DCO restore and Secure Erase is identical
//! regardless of OS - only how a single command gets packaged into an
//! ioctl differs (`SG_IO`/ATA PASS-THROUGH(16) on Linux,
//! `ATA_PASS_THROUGH_EX` on Windows). [`AtaTransport`] abstracts over
//! that difference so each sequence is written, and tested, exactly
//! once rather than once per platform.

use scrambled_core::{EraseCapabilities, Result, ScrambledError};

pub const OP_IDENTIFY: u8 = 0xec;
pub const OP_READ_NATIVE_MAX: u8 = 0xf8;
pub const OP_READ_NATIVE_MAX_EXT: u8 = 0x27;
pub const OP_SET_MAX: u8 = 0xf9;
pub const OP_SET_MAX_EXT: u8 = 0x37;
pub const OP_SECURITY_SET_PASS: u8 = 0xf1;
pub const OP_SECURITY_ERASE_PREPARE: u8 = 0xf3;
pub const OP_SECURITY_ERASE_UNIT: u8 = 0xf4;

/// Device Configuration Overlay - command byte is always this; the
/// actual sub-operation goes in the Feature register, per hdparm's
/// `--dco-*` handling.
pub const OP_DCO: u8 = 0xb1;
pub const DCO_FEATURE_RESTORE: u16 = 0xc0;

/// ATA device/head register bit selecting LBA addressing mode.
pub const USING_LBA: u8 = 1 << 6;

pub const ATA_STAT_ERR: u8 = 1 << 0;
pub const ATA_STAT_DRQ: u8 = 1 << 3;

const DEFAULT_TIMEOUT_MS: u32 = 15_000;
/// SECURITY ERASE UNIT can legitimately run for hours on spinning disks;
/// IDENTIFY words 89/90 report an estimate but a flat generous ceiling is
/// simpler and still correct.
const ERASE_TIMEOUT_MS: u32 = 24 * 60 * 60 * 1000;

#[derive(Default, Clone, Copy)]
pub struct AtaTaskfile {
    pub feature: u16,
    pub count: u16,
    pub lba: u64,
    pub device: u8,
    pub command: u8,
    pub lba48: bool,
}

/// What the device's taskfile registers held after the command
/// completed.
#[derive(Default, Debug, Clone, Copy)]
pub struct AtaResult {
    pub status: u8,
    pub error: u8,
    pub lba: u64,
}

impl AtaResult {
    /// Turns an ERR/DRQ status into an `Err`, otherwise passes `self`
    /// through - lets callers write `t.send(..)?.check(cmd)?` and get
    /// the result back for commands (like READ NATIVE MAX ADDRESS)
    /// that need the returned registers.
    pub fn check(self, command: u8) -> Result<Self> {
        if self.status & (ATA_STAT_ERR | ATA_STAT_DRQ) != 0 {
            return Err(ScrambledError::Unsupported(format!(
                "ATA command 0x{command:02x} reported error: status=0x{:02x} error=0x{:02x}",
                self.status, self.error
            )));
        }
        Ok(self)
    }
}

/// How a single ATA command reaches the device. Implementors only need
/// to get one command across correctly and report back the resulting
/// taskfile registers; the command sequences below are written once
/// against this trait.
pub trait AtaTransport {
    fn send(
        &mut self,
        tf: &AtaTaskfile,
        data: Option<&mut [u8]>,
        write: bool,
        timeout_ms: u32,
    ) -> Result<AtaResult>;
}

pub fn identify_device<T: AtaTransport>(t: &mut T) -> Result<[u8; 512]> {
    let mut buf = [0u8; 512];
    let tf = AtaTaskfile {
        count: 1,
        device: USING_LBA,
        command: OP_IDENTIFY,
        ..Default::default()
    };
    t.send(&tf, Some(&mut buf), false, DEFAULT_TIMEOUT_MS)?
        .check(OP_IDENTIFY)?;
    Ok(buf)
}

fn word(id: &[u8; 512], n: usize) -> u16 {
    u16::from_le_bytes([id[n * 2], id[n * 2 + 1]])
}

/// Pure parse of an IDENTIFY DEVICE data block into the capabilities we
/// care about. Kept separate from the transport so it can be unit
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

pub fn read_native_max_address<T: AtaTransport>(t: &mut T, lba48: bool) -> Result<u64> {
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
    let result = t
        .send(&tf, None, false, DEFAULT_TIMEOUT_MS)?
        .check(tf.command)?;
    Ok(result.lba)
}

/// Removes HPA by setting the max address back to the native max.
/// Non-volatile (count = 0) so the full capacity stays visible across
/// power cycles, which is what you want before a wipe.
pub fn set_max_address<T: AtaTransport>(t: &mut T, lba48: bool, native_max_lba: u64) -> Result<()> {
    let tf = AtaTaskfile {
        lba: native_max_lba,
        device: USING_LBA,
        command: if lba48 { OP_SET_MAX_EXT } else { OP_SET_MAX },
        lba48,
        ..Default::default()
    };
    t.send(&tf, None, true, DEFAULT_TIMEOUT_MS)?
        .check(tf.command)?;
    Ok(())
}

/// Resets the Device Configuration Overlay to its factory-default state,
/// removing any overlay-imposed capacity/feature restriction. This is a
/// bigger hammer than HPA removal - per the ATA spec (and hdparm's own
/// `--dco-restore` confirmation prompt) it can also reset other
/// negotiated features, not just capacity - but that's acceptable
/// immediately before a full wipe, which is the only time this tool
/// calls it.
pub fn dco_restore<T: AtaTransport>(t: &mut T) -> Result<()> {
    let tf = AtaTaskfile {
        feature: DCO_FEATURE_RESTORE,
        device: USING_LBA,
        command: OP_DCO,
        ..Default::default()
    };
    t.send(&tf, None, false, DEFAULT_TIMEOUT_MS)?
        .check(OP_DCO)?;
    Ok(())
}

/// 512-byte SECURITY SET PASSWORD data block with an empty *user*
/// password. ATA SECURITY ERASE UNIT requires a password to have been
/// set first; an all-zero user password is the common default used by
/// tools like hdparm when the caller doesn't want to manage a real one.
fn security_set_pass_payload() -> [u8; 512] {
    let mut data = [0u8; 512];
    // Word 17: Master Password Revision Code, default 0xFFFE.
    data[34] = 0xFE;
    data[35] = 0xFF;
    data
}

fn security_erase_unit_payload(enhanced: bool) -> [u8; 512] {
    let mut data = [0u8; 512];
    let control: u16 = if enhanced { 0b10 } else { 0b00 };
    data[0] = control as u8;
    data[1] = (control >> 8) as u8;
    data
}

/// Full ATA Secure Erase sequence: SET PASSWORD, ERASE PREPARE, ERASE
/// UNIT must be issued back-to-back per the ATA spec (no other command
/// in between). Caller is responsible for checking the drive isn't
/// frozen first - see [`is_security_frozen`].
pub fn ata_secure_erase<T: AtaTransport>(t: &mut T, enhanced: bool) -> Result<()> {
    let mut pass = security_set_pass_payload();
    let tf = AtaTaskfile {
        device: USING_LBA,
        command: OP_SECURITY_SET_PASS,
        ..Default::default()
    };
    t.send(&tf, Some(&mut pass), true, DEFAULT_TIMEOUT_MS)?
        .check(tf.command)?;

    let tf = AtaTaskfile {
        device: USING_LBA,
        command: OP_SECURITY_ERASE_PREPARE,
        ..Default::default()
    };
    t.send(&tf, None, false, DEFAULT_TIMEOUT_MS)?
        .check(tf.command)?;

    let mut erase = security_erase_unit_payload(enhanced);
    let tf = AtaTaskfile {
        device: USING_LBA,
        command: OP_SECURITY_ERASE_UNIT,
        ..Default::default()
    };
    t.send(&tf, Some(&mut erase), true, ERASE_TIMEOUT_MS)?
        .check(tf.command)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn erase_unit_payload_sets_enhanced_bit() {
        assert_eq!(security_erase_unit_payload(false)[0], 0b00);
        assert_eq!(security_erase_unit_payload(true)[0], 0b10);
    }

    /// Records every command sent to it instead of talking to real
    /// hardware, so the *sequencing* logic above (shared by both real
    /// backends) can be tested without SG_IO or ATA_PASS_THROUGH_EX.
    struct MockTransport {
        sent: Vec<u8>,
        responses: std::collections::HashMap<u8, AtaResult>,
    }

    impl MockTransport {
        fn new() -> Self {
            Self {
                sent: Vec::new(),
                responses: std::collections::HashMap::new(),
            }
        }
    }

    impl AtaTransport for MockTransport {
        fn send(
            &mut self,
            tf: &AtaTaskfile,
            _data: Option<&mut [u8]>,
            _write: bool,
            _timeout_ms: u32,
        ) -> Result<AtaResult> {
            self.sent.push(tf.command);
            Ok(self.responses.get(&tf.command).copied().unwrap_or_default())
        }
    }

    #[test]
    fn ata_secure_erase_sends_set_pass_prepare_then_erase_unit_in_order() {
        let mut t = MockTransport::new();
        ata_secure_erase(&mut t, false).unwrap();
        assert_eq!(
            t.sent,
            vec![
                OP_SECURITY_SET_PASS,
                OP_SECURITY_ERASE_PREPARE,
                OP_SECURITY_ERASE_UNIT
            ]
        );
    }

    #[test]
    fn ata_secure_erase_stops_if_set_pass_fails() {
        let mut t = MockTransport::new();
        t.responses.insert(
            OP_SECURITY_SET_PASS,
            AtaResult {
                status: ATA_STAT_ERR,
                ..Default::default()
            },
        );
        assert!(ata_secure_erase(&mut t, false).is_err());
        assert_eq!(t.sent, vec![OP_SECURITY_SET_PASS]);
    }
}
