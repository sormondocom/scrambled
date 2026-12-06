//! Software overwrite passes (single-pass zero/random, DoD 5220.22-M,
//! custom patterns) and their verification. Unlike the ATA/NVMe
//! firmware-level paths, this works on any block device regardless of
//! media or OS (HDD/SSD/NVMe/loopback, Linux/Windows/macOS) since it's
//! just reading and writing the device node directly through
//! `std::fs::File` - almost nothing platform-specific here, which is
//! why this module lives at the crate root rather than under a per-OS
//! backend. The one exception is durably flushing a pass (see `sync`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

use scrambled_core::{Result, ScrambledError, WipeMethod};

const CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB, divisible by 8

#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    Zero,
    One,
    /// Deterministic pseudo-random stream seeded once per erase; see
    /// [`pseudo_random_u64`] for why this can be verified at any offset
    /// without replaying the whole stream.
    Random(u64),
    /// Repeats the given bytes, cycling, for the life of the pass.
    Custom(Vec<u8>),
}

/// Expand a [`scrambled_core::WipeMethod`] into the concrete sequence of
/// overwrite passes it implies. `seed` is only consumed by passes that
/// need randomness; each random pass gets a different derived seed so
/// consecutive passes in e.g. Dod7Pass don't repeat identical content.
pub fn passes_for(method: &WipeMethod, seed: u64) -> Result<Vec<Pattern>> {
    use WipeMethod::*;
    Ok(match method {
        SinglePassZero => vec![Pattern::Zero],
        SinglePassRandom => vec![Pattern::Random(seed)],
        Dod3Pass => vec![Pattern::Zero, Pattern::One, Pattern::Random(seed)],
        Dod7Pass => vec![
            Pattern::Zero,
            Pattern::One,
            Pattern::Random(seed),
            Pattern::Zero,
            Pattern::One,
            Pattern::Random(seed.wrapping_add(1)),
        ],
        Custom { pattern, passes } => {
            if pattern.is_empty() {
                return Err(ScrambledError::Unsupported(
                    "custom pattern must not be empty".into(),
                ));
            }
            vec![Pattern::Custom(pattern.clone()); (*passes).max(1) as usize]
        }
        other => {
            return Err(ScrambledError::Unsupported(format!(
                "{other:?} is not a software overwrite method"
            )))
        }
    })
}

/// SplitMix64's mix step. Each `counter` value can be computed
/// independently of all the others, which is the whole point: `verify()`
/// can recompute the expected bytes at any absolute offset without
/// having to replay the stream from the start the way a conventional
/// seeded-RNG-with-internal-state approach would require.
fn pseudo_random_u64(seed: u64, counter: u64) -> u64 {
    let mut z = counter
        .wrapping_add(seed)
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Fill `buf`, which starts at absolute device offset `offset`, with the
/// given pattern. `offset` must be a multiple of 8 for the `Random`
/// case (always true for our callers: chunk starts are multiples of
/// `CHUNK_SIZE`, and sample offsets in `verify` are rounded down to a
/// multiple of 8).
fn fill_chunk(pattern: &Pattern, buf: &mut [u8], offset: u64) {
    match pattern {
        Pattern::Zero => buf.fill(0x00),
        Pattern::One => buf.fill(0xFF),
        Pattern::Random(seed) => {
            debug_assert_eq!(offset % 8, 0);
            let mut counter = offset / 8;
            let mut i = 0;
            while i < buf.len() {
                let r = pseudo_random_u64(*seed, counter).to_le_bytes();
                let n = (buf.len() - i).min(8);
                buf[i..i + n].copy_from_slice(&r[..n]);
                i += n;
                counter += 1;
            }
        }
        Pattern::Custom(bytes) => {
            let m = bytes.len();
            for (i, b) in buf.iter_mut().enumerate() {
                *b = bytes[(offset as usize + i) % m];
            }
        }
    }
}

/// Overwrite the full `size_bytes` of `file` with each pass in order,
/// flushing and fsyncing between passes so a later pass can't be
/// reordered by the page cache ahead of an earlier one's durability.
pub fn run(
    file: &mut File,
    size_bytes: u64,
    passes: &[Pattern],
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let total_work = size_bytes.saturating_mul(passes.len().max(1) as u64).max(1);
    let mut done: u64 = 0;
    let mut buf = vec![0u8; CHUNK_SIZE];

    for pattern in passes {
        file.seek(SeekFrom::Start(0))?;
        let mut offset: u64 = 0;
        while offset < size_bytes {
            let n = (size_bytes - offset).min(CHUNK_SIZE as u64) as usize;
            fill_chunk(pattern, &mut buf[..n], offset);
            file.write_all(&buf[..n])?;
            offset += n as u64;
            done += n as u64;
            progress((done as f64 / total_work as f64) as f32);
        }
        file.flush()?;
        sync(file)?;
    }
    Ok(())
}

/// Durably flush a pass to the device. On Unix this calls `fsync(2)`
/// directly rather than `File::sync_all`, because on macOS
/// `sync_all` tries `fcntl(F_FULLFSYNC)` first - a stronger guarantee
/// real rotational disks benefit from, but one that not every raw
/// device honors. Confirmed the hard way: an `hdiutil`-attached disk
/// image rejects it outright with `ENOTTY` ("Inappropriate ioctl for
/// device"), which took down the whole erase. Plain `fsync` is the
/// same primitive this module already relies on via `File::sync_all`
/// on Linux, so this isn't a weaker guarantee there - only macOS's
/// stronger-when-available path is affected.
#[cfg(unix)]
fn sync(file: &File) -> Result<()> {
    use std::os::unix::io::AsRawFd;
    let ret = unsafe { libc::fsync(file.as_raw_fd()) };
    if ret != 0 {
        return Err(ScrambledError::Io(std::io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(not(unix))]
fn sync(file: &File) -> Result<()> {
    file.sync_all().map_err(ScrambledError::Io)
}

const SAMPLE_LEN: u64 = 64 * 1024;

fn sample_offsets(size_bytes: u64) -> Vec<u64> {
    let mut offsets = vec![0u64];
    if size_bytes > SAMPLE_LEN * 2 {
        offsets.push((size_bytes / 2) & !7);
        offsets.push((size_bytes - SAMPLE_LEN) & !7);
    }
    offsets
}

/// Read back a handful of samples spread across the device and confirm
/// they match what the last overwrite pass should have left behind.
/// Exact for every pattern, including `Random`, since [`fill_chunk`] can
/// recompute the expected bytes at any offset independently.
pub fn verify(file: &mut File, size_bytes: u64, pattern: &Pattern) -> Result<()> {
    for off in sample_offsets(size_bytes) {
        let len = SAMPLE_LEN.min(size_bytes.saturating_sub(off)) as usize;
        if len == 0 {
            continue;
        }
        let mut actual = vec![0u8; len];
        file.seek(SeekFrom::Start(off))?;
        file.read_exact(&mut actual)?;

        let mut expected = vec![0u8; len];
        fill_chunk(pattern, &mut expected, off);

        if actual != expected {
            return Err(ScrambledError::VerificationFailed(format!(
                "content at offset {off} does not match the expected {pattern:?} pattern"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dod3pass_is_zero_one_random() {
        let passes = passes_for(&WipeMethod::Dod3Pass, 42).unwrap();
        assert_eq!(
            passes,
            vec![Pattern::Zero, Pattern::One, Pattern::Random(42)]
        );
    }

    #[test]
    fn dod7pass_has_six_passes_with_distinct_random_seeds() {
        let passes = passes_for(&WipeMethod::Dod7Pass, 42).unwrap();
        assert_eq!(passes.len(), 6);
        assert_eq!(passes[2], Pattern::Random(42));
        assert_eq!(passes[5], Pattern::Random(43));
    }

    #[test]
    fn custom_pattern_repeats_for_requested_passes() {
        let method = WipeMethod::Custom {
            pattern: vec![0xAA, 0xBB],
            passes: 3,
        };
        let passes = passes_for(&method, 0).unwrap();
        assert_eq!(passes.len(), 3);
        assert!(passes
            .iter()
            .all(|p| *p == Pattern::Custom(vec![0xAA, 0xBB])));
    }

    #[test]
    fn empty_custom_pattern_is_rejected() {
        let method = WipeMethod::Custom {
            pattern: vec![],
            passes: 1,
        };
        assert!(passes_for(&method, 0).is_err());
    }

    #[test]
    fn firmware_methods_are_rejected_here() {
        assert!(passes_for(&WipeMethod::NvmeSanitize, 0).is_err());
    }

    #[test]
    fn random_pattern_is_reproducible_at_any_offset() {
        let seed = 0x1234_5678;
        let mut a = vec![0u8; 64];
        fill_chunk(&Pattern::Random(seed), &mut a, 0);

        // Recomputing a sub-range starting at a later (8-aligned) offset
        // should match the corresponding slice of the full buffer -
        // this is the property verify() relies on.
        let mut b = vec![0u8; 32];
        fill_chunk(&Pattern::Random(seed), &mut b, 32);
        assert_eq!(&a[32..64], &b[..]);
    }

    #[test]
    fn custom_pattern_cycles_correctly_across_a_chunk_boundary() {
        let bytes = vec![1u8, 2, 3];
        let mut buf = vec![0u8; 7];
        fill_chunk(&Pattern::Custom(bytes), &mut buf, 1);
        // offset 1 -> cycle index 1,2,0,1,2,0,1
        assert_eq!(buf, vec![2, 3, 1, 2, 3, 1, 2]);
    }
}
