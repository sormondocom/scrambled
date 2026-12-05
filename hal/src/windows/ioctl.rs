//! Thin `DeviceIoControl` wrapper shared by enumeration and the
//! ATA/NVMe passthrough modules.

use std::ffi::c_void;

use scrambled_core::{Result, ScrambledError};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::IO::DeviceIoControl;

/// Issue one `DeviceIoControl` call with raw input/output byte buffers.
/// Buffers, not typed pointers, because several storage ioctls return a
/// fixed-size struct header followed by variable-length trailing data
/// (e.g. `STORAGE_DEVICE_DESCRIPTOR`'s inline strings, or
/// `VOLUME_DISK_EXTENTS`'s `Extents` array) that doesn't fit a single
/// `size_of::<T>()`-sized output.
pub fn ioctl_raw(handle: HANDLE, code: u32, input: &[u8], output: &mut [u8]) -> Result<u32> {
    let mut bytes_returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            code,
            input.as_ptr() as *const c_void,
            input.len() as u32,
            output.as_mut_ptr() as *mut c_void,
            output.len() as u32,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(ScrambledError::Io(std::io::Error::last_os_error()));
    }
    Ok(bytes_returned)
}

/// Same as [`ioctl_raw`] but the input is a fixed-size struct instead
/// of an already-serialized byte buffer - the common case for query
/// ioctls like `IOCTL_STORAGE_QUERY_PROPERTY`.
pub fn ioctl_typed_in<In>(handle: HANDLE, code: u32, input: &In, output: &mut [u8]) -> Result<u32> {
    let bytes = unsafe {
        std::slice::from_raw_parts(input as *const In as *const u8, std::mem::size_of::<In>())
    };
    ioctl_raw(handle, code, bytes, output)
}

/// Read a fixed-size `Out` struct straight out of an ioctl output
/// buffer that's at least `size_of::<Out>()` bytes. Callers are
/// responsible for only using this on buffers they sized correctly.
pub fn read_struct<Out: Copy>(buf: &[u8]) -> Out {
    debug_assert!(buf.len() >= std::mem::size_of::<Out>());
    unsafe { *(buf.as_ptr() as *const Out) }
}
