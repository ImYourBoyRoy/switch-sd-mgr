#!/usr/bin/env bash
# Repairs the FAT32 file system of a Switch SD card partition (cross-linked clusters, dirty bit).
# Run with sudo. Steps: refuse anything that is not a USB vfat partition, unmount it, save the
# reserved area and both FAT tables (the first 64 MiB on 64 KiB-cluster cards), record the read-only
# report, repair with fsck.fat -a, re-check, remount.
# Usage: sudo bash repair-sd-fat.sh <partition-or-label> [--yes] [--aggressive]
#   --aggressive adds a second pass, fsck.fat -y, which removes entries it cannot make sense of.
set -euo pipefail
# shellcheck source=lib/cards.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/cards.sh"
target="${1:-}"; confirm_flag="${2:-}"; mode="${3:-}"
[ -n "$target" ] || die "Usage: sudo bash $0 <partition-or-label> [--yes] [--aggressive]"
require_root
dev="$(resolve_partition "$target")"
disk="$(disk_of "$dev")"
require_usb "$disk"
[ "$(lsblk -dno FSTYPE "$dev")" = "vfat" ] || die "Refusing: $dev is not a vfat partition."
echo "Target: $dev  label='$(lsblk -dno LABEL "$dev")'  size=$(lsblk -dno SIZE "$dev")  disk=$disk"
confirm REPAIR "$confirm_flag"
user="$(real_user)"
out="$(user_home)/switch-sd-backups/fat-repair-$(date +%Y%m%d-%H%M%S)"; mkdir -p "$out"
unmount_all "$disk"
echo "Saving the reserved area and FAT tables (64 MiB) ..."
dd if="$dev" of="$out/fat-metadata-first-64MiB.img" bs=1M count=64 status=none
echo "Read-only report before repair ..."
fsck.fat -n -v "$dev" > "$out/fsck-before.txt" 2>&1 || true
echo "Repairing (fsck.fat -a) ..."
fsck.fat -a -v "$dev" > "$out/fsck-repair.txt" 2>&1 || true
if [ "$mode" = "--aggressive" ]; then
  echo "Second pass (fsck.fat -y) ..."
  fsck.fat -y -v "$dev" > "$out/fsck-repair-pass2.txt" 2>&1 || true
fi
echo "Re-checking ..."
if fsck.fat -n -v "$dev" > "$out/fsck-after.txt" 2>&1; then verdict="CLEAN"; else verdict="STILL HAS PROBLEMS (see fsck-after.txt)"; fi
chown -R "$user":"$user" "$out"; chmod 700 "$out"
echo "Remounting ..."; sudo -u "$user" udisksctl mount -b "$dev" || true
echo; echo "Result: $verdict"; echo "Reports and the metadata copy: $out"
tail -4 "$out/fsck-after.txt"
