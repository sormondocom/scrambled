//! Per-OS backends. Each module implements `scrambled_core::BlockDevice`
//! and an `enumerate_devices()` function; exactly one is compiled in for
//! the target platform.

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
