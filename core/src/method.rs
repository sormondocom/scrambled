use serde::{Deserialize, Serialize};

/// A standard or guideline a given wipe method can be claimed to satisfy.
/// This is documentation/traceability only — it is not a certification.
/// ADISA, NATO and ANSSI gate formal certification on an audited product
/// list, not just the algorithm, so these variants mean "technically
/// equivalent to", not "certified by".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Standard {
    Nist80088Clear,
    Nist80088Purge,
    Dod522022M,
    Adisa,
    Nato,
    Anssi,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WipeMethod {
    /// Single overwrite pass, all zero bytes.
    SinglePassZero,
    /// Single overwrite pass, CSPRNG-sourced data.
    SinglePassRandom,
    /// DoD 5220.22-M, 3-pass (zero, one, random).
    Dod3Pass,
    /// DoD 5220.22-M ECE, 7-pass.
    Dod7Pass,
    /// Firmware-level ATA Secure Erase (NIST 800-88 Purge).
    AtaSecureErase { enhanced: bool },
    /// Firmware-level NVMe Sanitize (NIST 800-88 Purge).
    NvmeSanitize,
    /// Cryptographic erase via NVMe/SED key destruction (NIST 800-88 Purge).
    CryptoErase,
    /// User-supplied byte pattern(s), repeated for `passes`.
    Custom { pattern: Vec<u8>, passes: u32 },
}

impl WipeMethod {
    /// Which standards this method can be documented against in the
    /// generated report. See the `Standard` doc comment above for the
    /// important caveat on what that claim does and doesn't mean.
    pub fn satisfies(&self) -> &'static [Standard] {
        use Standard::*;
        match self {
            WipeMethod::SinglePassZero | WipeMethod::SinglePassRandom => {
                &[Nist80088Clear]
            }
            WipeMethod::Dod3Pass | WipeMethod::Dod7Pass => {
                &[Nist80088Clear, Dod522022M]
            }
            WipeMethod::AtaSecureErase { .. }
            | WipeMethod::NvmeSanitize
            | WipeMethod::CryptoErase => &[Nist80088Purge, Adisa, Nato, Anssi],
            WipeMethod::Custom { .. } => &[],
        }
    }
}
