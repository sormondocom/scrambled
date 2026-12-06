# scrambled — Usage Guide

Walkthroughs for the situations people actually reach for a tool like
this, with real example output. For flag/key references, see the
[README](../README.md)'s [CLI reference](../README.md#cli-reference),
[TUI reference](../README.md#tui-reference) and
[Safety model](../README.md#safety-model) sections — this document is
scenarios, not a reference.

> ⚠️ Every scenario below ends with an irreversible step. Read the
> `--dry-run` output (CLI) or the Confirm screen (TUI) before pressing
> on. There is no undo.

## Contents

- [Wiping a drive before you sell, donate, or recycle it](#wiping-a-drive-before-you-sell-donate-or-recycle-it)
- [Batch-wiping several drives at once](#batch-wiping-several-drives-at-once)
- [Using a firmware Purge method instead of overwriting](#using-a-firmware-purge-method-instead-of-overwriting)
- [Bootable media: wiping the disk you're running from](#bootable-media-wiping-the-disk-youre-running-from)
- [Meeting a specific standard for an audit](#meeting-a-specific-standard-for-an-audit)
- [Troubleshooting](#troubleshooting)

---

## Wiping a drive before you sell, donate, or recycle it

The most common case: a secondary/external drive, or one pulled from a
machine you're retiring, that still has your data on it.

**1. Plug it in and find it.**

```
$ sudo scrambled list
/dev/sdb        Samsung SSD 870 EVO    S6PNNF0R123456     500107862016 bytes
```

(On Windows, run an Administrator terminal and use
`scrambled.exe list` — paths look like `\\.\PhysicalDrive1` instead.)

Match it by size and model, not by guessing — plugging in *only* the
drive you mean to wipe, then re-running `list` before and after, is
the simplest way to be certain which path is which.

**2. Dry-run it.**

```
$ sudo scrambled wipe /dev/sdb --method dod3 --dry-run
target:  /dev/sdb (Samsung SSD 870 EVO, SataSsd)
size:    500107862016 bytes
method:  Dod3Pass
dry run - no data was touched
```

If the target/size/kind don't look right, stop here — nothing has
been touched yet.

**3. Wipe it for real.**

```
$ sudo scrambled wipe /dev/sdb --method dod3
target:  /dev/sdb (Samsung SSD 870 EVO, SataSsd)
size:    500107862016 bytes
method:  Dod3Pass
progress: 100.0%
verified: true
```

`verified: true` means scrambled read back samples afterward and they
exactly match the pattern the wipe should have left — see
[Safety model](../README.md#safety-model) for what that does and
doesn't guarantee for firmware methods.

---

## Batch-wiping several drives at once

If you've got a pile of old drives to clear before disposal, the TUI's
multi-select is faster than running `wipe` once per drive.

```
$ sudo scrambled-tui
```

1. **Device List**: press `space` on each drive you want to include
   (a `[x]` marks it selected), then `enter`.
2. **Method Select**: pick a method with `↑`/`↓`, `enter`. Only
   methods every *currently selected* drive actually supports are
   listed — see
   [Using a firmware Purge method](#using-a-firmware-purge-method-instead-of-overwriting)
   below.
3. **Confirm**: review the full list of drives about to be erased,
   press `y`.
4. **Progress**: drives are processed one at a time; a "Completed"
   panel fills in below the progress bar as each one finishes. If one
   drive fails, it's recorded and the rest of the queue still runs —
   one bad drive doesn't stop the batch.
5. **Result**: a final pass/fail summary for every drive in the batch.
   Press any key to go back to the device list, or `q` to quit.

---

## Using a firmware Purge method instead of overwriting

Overwrite passes (zero/random/DoD) work on any drive but take time
proportional to its size. If your drive supports it, ATA Secure Erase
or NVMe Sanitize/Crypto Erase (NIST 800-88 *Purge*) erase at the
firmware level instead — typically much faster, especially on SSDs/NVMe
where a full multi-pass overwrite also fights the drive's own
wear-leveling.

**Via the TUI** (recommended for this): select your device(s) and look
at the Method Select screen. If "ATA Secure Erase", "NVMe Sanitize", or
"Crypto Erase" appears in the list, the TUI already confirmed every
selected device reports support for it — just pick it.

**Via the CLI**: only `nist-purge` is exposed today, and it always maps
to NVMe Sanitize regardless of what the target actually is:

```
$ sudo scrambled wipe /dev/nvme0n1 --method nist-purge --dry-run
```

This fails outright on anything that isn't NVMe (see
[Troubleshooting](#troubleshooting)) — the CLI doesn't yet query
capabilities before offering methods the way the TUI does. If your
drive is SATA/ATA rather than NVMe, use the TUI to get ATA Secure
Erase, or fall back to `--method dod3`/`--method zero`.

Not every platform can do this at all: macOS has no firmware Purge
path (System Integrity Protection blocks it) — see the README's
[Platform notes](../README.md#platform-notes).

---

## Bootable media: wiping the disk you're running from

You can't wipe the disk your OS is currently running from while it's
mounted — both front-ends refuse this on purpose (see
[Safety model](../README.md#safety-model)). To wipe an entire machine,
including its boot disk, before resale or disposal, boot *something
else* first.

**1. Get the ISO.** Either download the latest automatically built one
(rebuilt on every push to `main` and weekly):

```
https://github.com/sormondocom/scrambled/releases/download/live-iso/scrambled.iso
```

...or build it yourself (Linux only, needs `xorriso`, `musl-tools`, and
a Rust toolchain with the `x86_64-unknown-linux-musl` target):

```sh
bash iso/build.sh
```

Either way, this downloads/overlays scrambled's own static
`scrambled`/`scrambled-tui` binaries onto the official Alpine Linux
"standard" ISO. The build script's output lands at
`iso/build/scrambled.iso`.

**2. Write it to a USB drive:**

```sh
sudo dd if=iso/build/scrambled.iso of=/dev/sdX bs=4M status=progress
```

(`/dev/sdX` is the *USB drive*, not the one you're about to wipe —
double check with `lsblk` first. This step itself erases the USB
drive's previous contents.)

**3. Boot the target machine from that USB drive** (its firmware's
boot-device menu — usually F12/F2/Esc/Del at power-on). You land in a
live Alpine Linux root shell, already logged in, with a banner
reminding you how to use the tool:

```
scrambled -- open-source, cross-platform secure data erasure
--------------------------------------------------------------
You're in a live Alpine Linux environment with scrambled installed.
You are root already - no sudo needed.

  scrambled list                      list storage devices
  scrambled wipe <device> --dry-run   preview a wipe, touches nothing
  scrambled wipe <device> --method dod3
  scrambled-tui                       full-screen guided wipe
```

**4. From there, it's the same workflow as any other scenario above** —
`scrambled list`, dry-run, then wipe — except now the machine's own
boot disk shows up as just another device, since nothing is running
from it anymore, and you can erase it too.

This environment is disposable: nothing survives a reboot except
whatever drives you deliberately wiped.

---

## Meeting a specific standard for an audit

See the README's [Standards mapping](../README.md#standards-mapping)
table for which method aligns with which standard, and read its
footnote carefully: **ADISA, NATO and ANSSI gate formal certification
on an audited product list, not just the algorithm used.** Nothing in
this project is formally certified by any of them. If an audit
specifically requires certified-product sign-off, this tool can get
you technical equivalence, not the certificate — check with whoever
owns the compliance requirement before relying on it for that.

For NIST 800-88 or DoD 5220.22-M specifically, technical equivalence is
the actual bar, and this tool meets it directly:

- **NIST 800-88 Clear** → any overwrite method (`zero`, `random`,
  `dod3`, `dod7`).
- **NIST 800-88 Purge** → ATA Secure Erase, NVMe Sanitize, or Crypto
  Erase (see [above](#using-a-firmware-purge-method-instead-of-overwriting)
  for how to pick one).
- **DoD 5220.22-M** → `dod3` (3-pass) or `dod7` (7-pass, the ECE
  variant).

Whatever you choose, keep the terminal output (or a screenshot of the
TUI's Result screen) — this project deliberately doesn't produce
signed reports (see the project [Goals](../README.md#goals)), so plain
output is what you have for your own records.

---

## Troubleshooting

| Message | What it means | What to do |
|---|---|---|
| `no devices found - ...` | Not running elevated (`sudo`, or an Administrator terminal on Windows). | Re-run elevated. |
| `refusing to target the active boot device without --force` | scrambled thinks this is the disk the OS is running from. | Use `--force` only if you're certain and have a reason to override it, or boot from the [live ISO](#bootable-media-wiping-the-disk-youre-running-from) instead — the TUI has no override by design. |
| `drive does not report ATA Security feature set support` | The target doesn't support ATA Secure Erase. | Use an overwrite method (`dod3`, `zero`, ...) instead. |
| `crypto erase is only implemented for NVMe in this backend` | `CryptoErase`/`nist-purge`-style methods need an NVMe device. | Check `scrambled list`'s output for the device kind, or use the TUI, which only offers methods a device actually supports. |
| `firmware-level Purge isn't available on macOS: ...` | System Integrity Protection blocks raw ATA/NVMe passthrough on macOS; `diskutil secureErase` is deprecated/removed on current macOS too. | Use an overwrite method instead — it's fully supported on macOS. |
| `no overwrite pass recorded to verify` | `verify` was called without a prior `erase` in the same run. | Not reachable through normal CLI/TUI use; if you hit this, something else is driving the library directly. |
