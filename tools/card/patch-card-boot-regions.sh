#!/usr/bin/env bash
# Copies only the BOOT0/BOOT1 regions (image bytes 16 MiB..24 MiB) of an emuMMC image onto the emuMMC
# partition (partition 2) of a test card, then reads them back and compares. Touches nothing else.
# Use it after `firmware-install --apply --boot-only` brought the image up to date.
# Safety: a USB disk with a partition labelled SWITCHTEST, never one holding the main card's label.
# Usage: sudo bash patch-card-boot-regions.sh <disk-or-label> /path/to/emummc-image.img [--yes]
set -euo pipefail
# shellcheck source=lib/cards.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/cards.sh"
target="${1:-}"; img="${2:-}"; confirm_flag="${3:-}"
[ -n "$target" ] && [ -f "$img" ] || die "Usage: sudo bash $0 <disk-or-label> image.img [--yes]"
require_root
disk="$(resolve_disk "$target")"
require_usb "$disk"
lsblk -no LABEL "$disk" | grep -qxF "SWITCHTEST" || die "Refusing: no partition labelled SWITCHTEST on $disk."
refuse_if_label_on_disk "$disk" "$MAIN_CARD_LABEL"
part="${disk}2"; [ -b "$part" ] || die "Refusing: $part not found."
echo "Disk $disk  labels: $(lsblk -no LABEL "$disk" | tr '\n' ' ')| writing 8 MiB (BOOT0+BOOT1) to $part"
confirm PATCH "$confirm_flag"
unmount_all "$disk"
dd if="$img" of="$part" bs=1M skip=16 seek=16 count=8 conv=fsync status=none
sync
want="$(sha256_of_range "$img" 8388608 16777216)"
got="$(sha256_of_range "$part" 8388608 16777216)"
if [ "$want" = "$got" ]; then echo "VERIFIED: BOOT0/BOOT1 on $part match the image ($got)"; else die "MISMATCH want=$want got=$got"; fi
