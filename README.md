# scrambled <img src="assets/logo.svg" width="36" valign="middle" alt="scrambled logo: a retro CRT monitor showing a scrambled egg on screen">

[![CI](https://github.com/sormondocom/scrambled/actions/workflows/ci.yml/badge.svg)](https://github.com/sormondocom/scrambled/actions/workflows/ci.yml)
[![Publish live ISO](https://github.com/sormondocom/scrambled/actions/workflows/publish-iso.yml/badge.svg)](https://github.com/sormondocom/scrambled/actions/workflows/publish-iso.yml)
[![Publish binaries](https://github.com/sormondocom/scrambled/actions/workflows/publish-binaries.yml/badge.svg)](https://github.com/sormondocom/scrambled/actions/workflows/publish-binaries.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

Open-source, cross-platform secure data erasure, free for anyone —
no paywalled tiers, no licensing, no special permission required.

> ### 📀 [Download the live-boot ISO](https://github.com/sormondocom/scrambled/releases/download/live-iso/scrambled.iso)
>
> Always the latest automatic build — rebuilt on every push to `main`
> and weekly, and never published unless it just passed a real QEMU
> boot test (badge above). Boot it to wipe a disk your running OS
> can't touch, including its own boot disk.
>
> [`.sha256`](https://github.com/sormondocom/scrambled/releases/download/live-iso/scrambled.iso.sha256) ·
> [release page](https://github.com/sormondocom/scrambled/releases/tag/live-iso) ·
> [build it yourself](docs/USAGE.md#bootable-media-wiping-the-disk-youre-running-from) ·
> this is a rolling link, not a versioned release

> ### 📦 Download prebuilt binaries
>
> Always the latest automatic build — rebuilt on every push to
> `main` (badge above). Each archive bundles the `scrambled` CLI and
> `scrambled-tui` binaries for that platform, plus the README and
> LICENSE.
>
> | Platform | Architecture | Download |
> |---|---|---|
> | Linux | x86_64 | [`scrambled-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/sormondocom/scrambled/releases/download/builds/scrambled-x86_64-unknown-linux-gnu.tar.gz) |
> | Linux | arm64 | [`scrambled-aarch64-unknown-linux-gnu.tar.gz`](https://github.com/sormondocom/scrambled/releases/download/builds/scrambled-aarch64-unknown-linux-gnu.tar.gz) |
> | Windows | x86_64 | [`scrambled-x86_64-pc-windows-msvc.zip`](https://github.com/sormondocom/scrambled/releases/download/builds/scrambled-x86_64-pc-windows-msvc.zip) |
> | Windows | arm64 | [`scrambled-aarch64-pc-windows-msvc.zip`](https://github.com/sormondocom/scrambled/releases/download/builds/scrambled-aarch64-pc-windows-msvc.zip) |
> | macOS | Intel (x86_64) | [`scrambled-x86_64-apple-darwin.tar.gz`](https://github.com/sormondocom/scrambled/releases/download/builds/scrambled-x86_64-apple-darwin.tar.gz) |
> | macOS | Apple Silicon (arm64) | [`scrambled-aarch64-apple-darwin.tar.gz`](https://github.com/sormondocom/scrambled/releases/download/builds/scrambled-aarch64-apple-darwin.tar.gz) |
>
> [`SHA256SUMS.txt`](https://github.com/sormondocom/scrambled/releases/download/builds/SHA256SUMS.txt) ·
> [release page](https://github.com/sormondocom/scrambled/releases/tag/builds) ·
> this is a rolling link, not a versioned release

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

---

## Quickstart

> ⚠️ **This tool permanently destroys data.** `scrambled wipe` and the
> TUI's erase step are irreversible by design — that's the entire
> point of the project. Always run `--dry-run` (CLI) first, or just
> read the Confirm screen carefully (TUI), before pointing it at a
> real device. There is no undo.

### 1. Build

Requires a Rust toolchain ([rustup.rs](https://rustup.rs)) — no other
prerequisites on Linux or Windows.

```sh
cargo build --release --workspace
```

Binaries land in `target/release/`: `scrambled` (CLI) and
`scrambled-tui` (TUI).

### 2. List devices

Both backends need to run elevated for anything beyond this step; on
Windows, elevation is required even just to list devices (see
[Platform notes](#platform-notes)).

```sh
# Linux
sudo ./target/release/scrambled list

# Windows (Administrator PowerShell/cmd)
.\target\release\scrambled.exe list
```

```
/dev/sdb        Samsung SSD 870 EVO    S6PNNF0R123456     500107862016 bytes
```

Tab-separated: path, model, serial, size in bytes. Copy the exact
`path` for the next step — that's what `wipe` expects.

### 3. Dry-run before trusting it with anything real

```sh
sudo ./target/release/scrambled wipe /dev/sdb --method dod3 --dry-run
```

Prints the target, size, and chosen method, then exits. No data is
touched.

### 4. Erase for real (irreversible)

```sh
sudo ./target/release/scrambled wipe /dev/sdb --method dod3
```

Shows a live progress percentage, then reads back samples to verify
the wipe took effect and reports `verified: true`/`false`.

### 5. Or drive it from the full-screen TUI

```sh
sudo ./target/release/scrambled-tui
```

Same safety model as the CLI, plus multi-device batches and
capability-aware method selection — see [TUI reference](#tui-reference)
below.

---

## CLI reference

### `scrambled list`

Lists every storage device scrambled can see. Prints a hint instead of
a silently empty list when nothing is found (almost always a missing
`sudo`/elevation).

### `scrambled wipe <device> [--method <method>] [--dry-run] [--force]`

| Flag | Meaning |
|---|---|
| `<device>` | Exact path from `scrambled list`, e.g. `/dev/sdb` or `\\.\PhysicalDrive1`. |
| `--method <m>` | `zero`, `random`, `dod3` (default), `dod7`, or `nist-purge`. See below. |
| `--dry-run` | Print the plan; touch nothing. |
| `--force` | Required to target the device scrambled thinks is the active boot disk. Without it, that's refused outright — see [Safety model](#safety-model). |

Method values:

| Value | Maps to | Notes |
|---|---|---|
| `zero` | Single pass, all-zero | NIST 800-88 Clear |
| `random` | Single pass, random | NIST 800-88 Clear |
| `dod3` | DoD 5220.22-M, 3-pass | NIST 800-88 Clear + DoD 5220.22-M |
| `dod7` | DoD 5220.22-M ECE, 7-pass | NIST 800-88 Clear + DoD 5220.22-M |
| `nist-purge` | NVMe Sanitize (Block Erase) | **Only works on an NVMe device** — see note below |

The `--method` set is intentionally small and fixed, which is where
`nist-purge` is a known simplification: it always maps to NVMe
Sanitize regardless of what the target device actually is, so it'll
simply fail on anything that isn't NVMe. The CLI doesn't yet query a
device's real capabilities before offering methods for it — the TUI
does (next section). ATA Secure Erase and NVMe Crypto Erase aren't
exposed via the CLI's `--method` flag at all yet.

Before erasing, `wipe` also makes a best-effort attempt to remove any
HPA/DCO hidden area on the device (silently skipped if there's nothing
to remove, or if the device doesn't support the ATA commands involved
— e.g. NVMe, which has no HPA/DCO concept).

---

## TUI reference

Screen flow: **Device List → Method Select → Confirm → Progress → Result**.

| Screen | Keys |
|---|---|
| Device List | `space` toggle select · `↑`/`↓`/`j`/`k` move · `enter` next (needs ≥1 selected) · `r` refresh · `q`/`esc` quit |
| Method Select | `↑`/`↓`/`j`/`k` move · `enter` next · `q`/`esc` back |
| Confirm | `y` **ERASE** · `n`/`esc` back |
| Progress | none — runs to completion, no mid-erase cancellation yet |
| Result | any other key → back to Device List · `q`/`esc` quit |

Unlike the CLI, the TUI queries every selected device's actual erase
capabilities before showing the method list: a firmware method (ATA
Secure Erase, NVMe Sanitize, Crypto Erase) is only offered when *all*
currently-selected devices report support for it. Select devices of
mixed capability and you'll only see the software overwrite passes,
which always work regardless of media.

You can select and erase multiple devices in one run — they're
processed one at a time, in order. If one device fails, that failure
is recorded and the rest of the queue still runs; nothing in the batch
is skipped because an earlier device had a problem.

---

## Safety model

- **Boot-device protection.** Both front-ends refuse to target the
  device scrambled thinks is backing the running OS
  (`DeviceInfo::is_boot_device`). The CLI has `--force` as a deliberate
  power-user escape hatch; the TUI has no override by design — it's
  meant to be the guided, harder-to-misuse path.
- **Dry-run first.** `--dry-run` never opens the device for writing.
  Use it to confirm you've got the right path before doing anything
  irreversible.
- **Verification.** For software overwrite methods, `verified: true`
  means scrambled read back samples from the device and they exactly
  match what the chosen pattern should have left behind (including for
  random patterns — see `hal/src/overwrite.rs`). For firmware Purge
  methods (ATA Secure Erase, NVMe Sanitize/Crypto Erase), verification
  only confirms the device is still responsive to reads; NIST 800-88
  treats Purge as trusted via the device's own attestation, not
  something re-checked from the outside.
- **Partial failure doesn't hide.** If a wipe or verify step fails,
  that's reported as `false`/an error, never silently treated as
  success.

---

## Standards mapping

| Method | NIST 800-88 | DoD 5220.22-M | ADISA / NATO / ANSSI |
|---|---|---|---|
| Zero / Random (single pass) | Clear | — | — |
| DoD 3-/7-pass | Clear | ✓ | — |
| ATA Secure Erase | Purge | — | technical equivalent* |
| NVMe Sanitize / Crypto Erase | Purge | — | technical equivalent* |

\* ADISA, NATO and ANSSI gate *formal* certification on an audited
product list, not just the algorithm used. Nothing here is formally
certified by any of them — this table describes technical equivalence
only. See [Goals](#goals).

---

## Platform notes

- **Linux**: most complete backend — fewest OS restrictions on raw
  ATA/NVMe passthrough.
- **Windows**: requires elevation for everything, including plain
  enumeration — confirmed against real hardware, opening a
  `\\.\PhysicalDriveN` handle fails with "Access is denied" for a
  non-admin process even for a read-only query. The target volume must
  also be dismounted/locked before any destructive ioctl.
- **macOS**: System Integrity Protection blocks raw ATA/NVMe
  passthrough, so there's no firmware-level Purge path here —
  `AtaSecureErase`/`NvmeSanitize`/`CryptoErase` all return a clear
  "unsupported" error rather than silently downgrading to a weaker
  method. `diskutil secureErase`, which could otherwise have stood in
  for it, was deprecated in Catalina ("no longer considered safe", per
  Apple's own man page) and removed entirely in Ventura, so this
  backend doesn't call it. Software overwrite is real: enumeration and
  capability queries go through `diskutil -plist`, and erase/verify
  operate on the raw device node (`/dev/rdiskN`), same as Linux/Windows.
  Serial numbers are left blank — `diskutil info`'s standard dict
  doesn't reliably expose one for every bus type, and guessing at a key
  that might not exist seemed worse than an honest blank.

---

## Status

All three backends are real. Each does enumeration and software
overwrite passes (zero/random/DoD 3- & 7-pass/custom) with exact
verification:

| | Linux | Windows | macOS |
|---|---|---|---|
| Enumeration | `/sys/block` | `IOCTL_STORAGE_QUERY_PROPERTY` | `diskutil -plist` |
| Overwrite erase/verify | raw block device | raw block device | `/dev/rdiskN` |
| ATA Secure Erase, NVMe Sanitize/Crypto Erase | `SG_IO`/NVMe admin ioctls | `IOCTL_ATA_PASS_THROUGH`/`IOCTL_STORAGE_PROTOCOL_COMMAND` | not available (SIP; see [Platform notes](#platform-notes)) |
| ATA HPA/DCO removal | ✓ | ✓ | n/a |

The command *sequencing* for Linux/Windows's ATA/NVMe logic is written
once in `hal/src/ata.rs` and shared between the two backends — only
the low-level "get one command to the device" step differs per OS.

CI exercises the overwrite/verify path against a real block device on
all three platforms: a disposable loopback device on Linux, a
disposable VHD attached as a physical disk (via `diskpart`) on
Windows, a disposable disk image attached via `hdiutil` on macOS. The
Windows backend's enumeration and dry-run path have also been
confirmed against real local hardware (six physical drives correctly
identified, boot-drive protection correctly refusing an unforced wipe
of the boot disk) — the macOS backend hasn't had that kind of by-hand
confirmation, since no Mac was available while building it; its first
real execution of any kind is the CI job above.

The TUI (`tui/`) is a working first version — see
[TUI reference](#tui-reference) above. Processing runs synchronously
on the main thread today (the progress callback redraws directly), so
there's no mid-erase cancellation yet; a reasonable follow-up, not
needed for a working first version.

The live-boot ISO (`iso/build.sh`) is real too: it takes the official,
Alpine-signed "standard" ISO as-is (no kernel/initramfs rebuild) and
overlays scrambled's own static binaries via an `apkovl` - the same
mechanism Alpine's own local-config/live-persistence feature uses.
See [Usage](docs/USAGE.md#bootable-media-wiping-the-disk-youre-running-from)
for what that's for and how to use it. CI builds it and boots it for
real in QEMU, grepping the serial console for our own `/etc/motd` text
as proof the overlay actually landed on the live system and it
reached a usable root shell - not just that the ISO tool exited 0.
See the download link at the top of this page to grab a prebuilt copy
instead of building it yourself.

## Documentation

- [docs/USAGE.md](docs/USAGE.md) — walkthroughs for common scenarios
  (wiping a drive before resale, batch-wiping several drives, wiping
  the disk you're currently booted from, troubleshooting) with real
  example output.

## Layout

```
core/   platform-agnostic engine: device model, wipe methods, job
        scheduling, verification, reporting
hal/    per-OS backends implementing core's BlockDevice trait
cli/    command-line front-end
tui/    full-screen UI, built on ratatui
iso/    live-boot ISO build script (Alpine + an apkovl overlay)
docs/   usage walkthroughs, see docs/USAGE.md
```

## License

GPL-3.0-or-later — see [LICENSE](LICENSE).
