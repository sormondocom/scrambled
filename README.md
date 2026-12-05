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

The Linux and Windows backends are both real. Each does: enumeration
(`/sys/block` on Linux, `IOCTL_STORAGE_QUERY_PROPERTY` on Windows),
software overwrite passes (zero/random/DoD 3- & 7-pass/custom) with
exact verification, ATA Secure Erase and NVMe Sanitize/Crypto Erase
(`SG_IO`/NVMe admin ioctls on Linux, `IOCTL_ATA_PASS_THROUGH`/
`IOCTL_STORAGE_PROTOCOL_COMMAND` on Windows), and ATA HPA/DCO detection
and removal. The command *sequencing* for all of that ATA/NVMe logic is
written once in `hal/src/ata.rs` and shared between the two backends -
only the low-level "get one command to the device" step differs per
OS. CI exercises the overwrite/verify path against a real loopback
block device on Linux; the Windows backend's enumeration and dry-run
path have been confirmed against real local hardware (six physical
drives correctly identified, boot-drive protection correctly refusing
an unforced wipe of the boot disk) but not CI-automated, since GitHub's
Windows runners don't expose a disposable virtual disk the way Linux's
loopback devices do.

The macOS backend is still a `NotImplemented` stub — see
`hal/src/macos`.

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
- **Windows**: requires elevation for everything, including plain
  enumeration - confirmed against real hardware, opening a
  `\\.\PhysicalDriveN` handle fails with "Access is denied" for a
  non-admin process even for a read-only query. The target volume must
  also be dismounted/locked before any destructive ioctl.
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
