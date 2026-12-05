//! Exercises the real Linux backend end-to-end against a disposable
//! loopback device, so CI proves the overwrite/verify path actually
//! touches a block device rather than only type-checking.
//!
//! Needs a device the test is allowed to destroy, named by the
//! `SCRAMBLED_TEST_DEVICE` env var (e.g. a `losetup`-attached loop
//! device backed by a throwaway file - see `.github/workflows/ci.yml`).
//! Skips gracefully when that isn't set, so `cargo test` on a developer
//! machine without a prepared loop device doesn't fail.

#![cfg(target_os = "linux")]

use scrambled_core::{BlockDevice, DeviceInfo, DeviceKind, WipeMethod};
use scrambled_hal::platform;

fn test_device() -> Option<DeviceInfo> {
    let path = std::env::var("SCRAMBLED_TEST_DEVICE").ok()?;
    let devices = platform::enumerate_devices().expect("enumerate_devices should not fail");
    devices.into_iter().find(|d| d.path == path).or_else(|| {
        // Loop devices set up just before the test may not show up under
        // /sys/block with useful attrs in every CI image; fall back to a
        // manually-built DeviceInfo sized from the block device itself.
        let size_bytes = std::fs::metadata(&path).ok()?.len();
        Some(DeviceInfo {
            path,
            model: "test-loop".into(),
            serial: "test".into(),
            kind: DeviceKind::Unknown,
            size_bytes,
            is_boot_device: false,
        })
    })
}

#[test]
fn overwrite_then_verify_round_trip() {
    let Some(info) = test_device() else {
        eprintln!("SCRAMBLED_TEST_DEVICE not set; skipping (needs a disposable loop device)");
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
        eprintln!("SCRAMBLED_TEST_DEVICE not set; skipping");
        return;
    };
    let mut dev = platform::Device::open(info);
    assert!(dev.verify(WipeMethod::SinglePassZero).is_err());
}
