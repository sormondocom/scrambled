#!/usr/bin/env bash
# Builds a bootable live-boot image: the official Alpine Linux
# "standard" ISO (signed, maintained, proven to boot - this script
# does not rebuild the kernel/initramfs) plus an apkovl overlay
# bundling scrambled's own binaries.
#
# Why this works: Alpine's boot process (nlplug-findfs, part of
# mkinitfs) scans every mounted/plugged filesystem for any file whose
# name matches "*.apkovl.tar.gz*" - no kernel boot parameter and no
# hostname match required (confirmed directly against
# nlplug-findfs.c's `fnmatch("*.apkovl.tar.gz*", ...)`, not assumed).
# Whatever it finds gets tar-extracted onto the live root filesystem
# before handoff to init. So dropping one such file at the ISO's root
# is enough; no kernel/initramfs rebuild needed.
#
# The ISO itself is remastered with `xorriso -boot_image any replay`,
# the documented technique for adding files to an existing bootable
# ISO while exactly preserving its boot catalog (isohybrid MBR + El
# Torito), rather than reconstructing that by hand.
#
# Requires: curl, xorriso, sha256sum, a Rust toolchain with the
# x86_64-unknown-linux-musl target and a musl linker (Ubuntu:
# `apt-get install musl-tools`) installed. Linux-only (cross-linking a
# musl binary isn't supported from this project's Windows dev
# machine, which is why this has only ever been validated in CI - see
# the project history for that machine's other backends).

set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$HERE/.." && pwd)"
WORK="${1:-$HERE/build}"
OUT="$WORK/scrambled.iso"
TARGET=x86_64-unknown-linux-musl
ALPINE_DIR_URL="https://dl-cdn.alpinelinux.org/alpine/latest-stable/releases/x86_64"

rm -rf "$WORK"
mkdir -p "$WORK"
cd "$WORK"

echo "==> Resolving the current Alpine standard ISO"
iso_name=$(curl -fsSL "$ALPINE_DIR_URL/" | grep -oE 'alpine-standard-[0-9.]+-x86_64\.iso' | sort -u | tail -1)
[ -n "$iso_name" ] || { echo "could not determine the Alpine ISO filename" >&2; exit 1; }
echo "    $iso_name"

echo "==> Downloading and verifying $iso_name"
curl -fsSL -o "$iso_name" "$ALPINE_DIR_URL/$iso_name"
curl -fsSL -o "$iso_name.sha256" "$ALPINE_DIR_URL/$iso_name.sha256"
sha256sum -c "$iso_name.sha256"

echo "==> Building static Linux binaries ($TARGET)"
rustup target add "$TARGET" >/dev/null
( cd "$REPO_ROOT" && cargo build --release --target "$TARGET" -p scrambled-cli -p scrambled-tui )

echo "==> Building the apkovl overlay"
overlay="$WORK/overlay"
rm -rf "$overlay"
mkdir -p "$overlay/usr/local/bin" "$overlay/etc"

bin_dir="$REPO_ROOT/target/$TARGET/release"
cp "$bin_dir/scrambled" "$overlay/usr/local/bin/scrambled"
cp "$bin_dir/scrambled-tui" "$overlay/usr/local/bin/scrambled-tui"
chmod 755 "$overlay/usr/local/bin/scrambled" "$overlay/usr/local/bin/scrambled-tui"

cat > "$overlay/etc/motd" <<'EOF'

  scrambled -- open-source, cross-platform secure data erasure
  --------------------------------------------------------------
  You're in a live Alpine Linux environment with scrambled installed.
  You are root already - no sudo needed.

    scrambled list                      list storage devices
    scrambled wipe <device> --dry-run   preview a wipe, touches nothing
    scrambled wipe <device> --method dod3
    scrambled-tui                       full-screen guided wipe

  This environment is disposable: nothing you do here, other than
  wiping a disk on purpose, survives a reboot.

EOF

( cd "$overlay" && tar -czf "$WORK/scrambled.apkovl.tar.gz" etc usr )

echo "==> Remastering the ISO"
xorriso \
    -indev "$WORK/$iso_name" \
    -outdev "$OUT" \
    -map "$WORK/scrambled.apkovl.tar.gz" /scrambled.apkovl.tar.gz \
    -boot_image any replay \
    -compliance no_emul_toc \
    -padding included

echo "==> Done: $OUT"
echo "    Write it to a USB drive with: dd if=$OUT of=/dev/sdX bs=4M status=progress"
