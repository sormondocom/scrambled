# scrambled

Open-source, cross-platform secure data erasure — a DBAN successor that
isn't limited to a crippled free edition.

## Goals

- Permanent erasure via both overwrite patterns (DoD 5220.22-M 3-/7-pass,
  single-pass zero/random) and firmware-level methods (ATA Secure Erase,
  NVMe Sanitize, Crypto Erase).
- Detection and removal of HPA/DCO and other hidden areas so wipes cover
  the full physical extent of a drive, not just the addressable range.
- Documented alignment with NIST 800-88 (Clear/Purge), DoD 5220.22-M,
  ADISA, NATO and ANSSI methodologies. **Note:** ADISA/NATO/ANSSI gate
  formal certification on an audited product list, not just the
  algorithm used — this project aims for technical equivalence, not a
  claim of formal certification.
- No signed reports, licensing, or paywalled tiers. Free for anyone.

## Status

The Linux backend is real: `/sys/block` enumeration, software overwrite
passes (zero/random/DoD 3- & 7-pass/custom) with exact verification,
ATA Secure Erase and NVMe Sanitize/Crypto Erase over `SG_IO`/NVMe admin
ioctls, and ATA HPA detection/removal. CI exercises the overwrite/verify
path against a real loopback block device, not a mock. DCO removal and
the Windows/macOS backends are still `NotImplemented` stubs — see
`hal/src/{linux,windows,macos}`.

## Layout

```
core/   platform-agnostic engine: device model, wipe methods, job
        scheduling, verification, reporting
hal/    per-OS backends implementing core's BlockDevice trait
cli/    command-line front-end
tui/    full-screen UI for the live-boot ISO (DBAN-style), not yet built
iso/    live-boot image build scripts (not yet started)
```

## Platform notes

- **Linux**: most complete backend — fewest OS restrictions on raw
  ATA/NVMe passthrough.
- **Windows**: requires elevation; the target volume must be
  dismounted/locked before any destructive ioctl.
- **macOS**: System Integrity Protection blocks raw ATA/NVMe passthrough,
  so this backend wraps `diskutil secureErase`/APFS crypto-erase rather
  than issuing firmware commands directly. This is a real capability gap,
  not a bug.

## Building

```
cargo build --workspace
```

## License

GPL-3.0-or-later — see [LICENSE](LICENSE).
