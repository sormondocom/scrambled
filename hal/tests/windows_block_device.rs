//! Exercises the real Windows backend end-to-end against a disposable
//! VHD attached as a physical disk, so CI proves the overwrite/verify
//! path actually touches a block device rather than only
//! type-checking - the Windows analogue of the Linux loopback
//! integration test.
//!
//! Needs a disk the test is allowed to destroy, named by the
//! `SCRAMBLED_TEST_DEVICE` env var (e.g. `\\.\PhysicalDrive2` for a
//! VHD attached via `diskpart` - see `.github/workflows/ci.yml`).
//! Skips gracefully when that isn't set. Requires an elevated process,
//! same as the rest of this backend (confirmed against real hardware -
//! see the Windows backend's module docs).

#![cfg(target_os = "windows")]

use scrambled_core::{BlockDevice, DeviceInfo, WipeMethod};
use scrambled_hal::platform;

fn test_device() -> Option<DeviceInfo> {
    let path = std::env::var("SCRAMBLED_TEST_DEVICE").ok()?;
    let devices = platform::enumerate_devices().expect("enumerate_devices should not fail");
    devices.into_iter().find(|d| d.path == path)
}

#[test]
fn overwrite_then_verify_round_trip() {
    let Some(info) = test_device() else {
        eprintln!(
            "SCRAMBLED_TEST_DEVICE not set or not found; skipping (needs a disposable VHD \
             attached as a physical disk, and an elevated process)"
        );
        return;
    };

    let mut dev = platform::Device::open(info);

    for method in [
        WipeMethod::SinglePassZero,
        WipeMethod::SinglePassRandom,
        WipeMethod::Dod3Pass,
    ] {
        dev.erase(method.clone(), &mut |_p| {}).unwrap_or_else(|e| {
            panic!("erase({method:?}) failed: {e}");
        });
        dev.verify(method.clone()).unwrap_or_else(|e| {
            panic!("verify({method:?}) failed: {e}");
        });
    }
}

#[test]
fn verify_fails_without_a_prior_erase() {
    let Some(info) = test_device() else {
        eprintln!("SCRAMBLED_TEST_DEVICE not set or not found; skipping");
        return;
    };
    let mut dev = platform::Device::open(info);
    assert!(dev.verify(WipeMethod::SinglePassZero).is_err());
}
