//! Per-OS backends. Each module implements `scrambled_core::BlockDevice`
//! and an `enumerate_devices()` function; exactly one is compiled in for
//! the target platform.

// Both of these are shared by whichever backends actually consume them
// (currently Linux and Windows) and gated out everywhere else, so an
// unimplemented backend like macOS's current stub doesn't trip
// dead-code lints for functions nothing on that platform calls yet.

/// Software overwrite passes and verification - pure `std::fs::File`
/// I/O, so shared unchanged by every OS backend rather than duplicated
/// per platform.
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod overwrite;

/// ATA command set and sequencing (IDENTIFY, HPA removal, DCO restore,
/// Secure Erase), transport-agnostic - see `ata::AtaTransport`.
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod ata;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub use linux as platform;

#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
pub use windows as platform;

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos as platform;

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
compile_error!("scrambled-hal has no backend for this target platform yet");
