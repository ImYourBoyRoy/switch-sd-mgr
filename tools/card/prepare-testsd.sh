#!/usr/bin/env bash
# Prepares a spare microSD as a Switch test card: a FAT32 partition for the Atmosphere/Hekate files and,
# at the end, a raw emuMMC partition holding a verified image. The layout mirrors a Hekate-made card
# (MBR; type 0x0c then 0xe0, emuMMC partition 16 MiB aligned). It WIPES the card.
# Safety: a USB disk of a plausible size, never one holding the main card's label.
# Usage: sudo bash prepare-testsd.sh <disk-or-label> /path/to/emummc-image.img [--yes]
set -euo pipefail
# shellcheck source=lib/cards.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/cards.sh"
target="${1:-}"; img="${2:-}"; confirm_flag="${3:-}"
[ -n "$target" ] && [ -f "$img" ] || die "Usage: sudo bash $0 <disk-or-label> image.img [--yes]"
require_root
disk="$(resolve_disk "$target")"
require_usb "$disk"
refuse_if_label_on_disk "$disk" "$MAIN_CARD_LABEL"
sectors="$(cat "/sys/block/$(basename "$disk")/size")"
{ [ "$sectors" -ge 60000000 ] && [ "$sectors" -le 130000000 ]; } || die "Refusing: $sectors sectors is not a 32-64 GiB card."
imgsize="$(stat -c %s "$img")"; imgsectors=$((imgsize / 512))
echo "Disk: $disk  $(lsblk -dno SIZE "$disk")  ($sectors sectors)   Image: $img ($imgsectors sectors)"
lsblk -o NAME,SIZE,LABEL,FSTYPE "$disk"
confirm WIPE "$confirm_flag"
unmount_all "$disk"
p2start=$(( (sectors - imgsectors) / 32768 * 32768 )); p1start=32768; p1size=$(( p2start - p1start ))
echo "Partitioning: p1 start=$p1start size=$p1size (FAT32) | p2 start=$p2start size=$imgsectors (emuMMC)"
wipefs -a "$disk" >/dev/null
sfdisk --quiet "$disk" <<SFD
label: dos
unit: sectors
${disk}1 : start=$p1start, size=$p1size, type=c
${disk}2 : start=$p2start, size=$imgsectors, type=e0
SFD
udevadm settle; partprobe "$disk"; sleep 2
echo "Formatting FAT32 (64 KiB clusters, label SWITCHTEST) ..."
mkfs.vfat -F 32 -s 128 -n SWITCHTEST "${disk}1" >/dev/null
echo "Writing the emuMMC image (direct writes, no page cache) ..."
dd if="$img" of="${disk}2" bs=4M oflag=direct conv=fsync status=progress
sync
echo "Verifying: hashing the image and reading it back from the card ..."
want="$(sha256_of_range "$img")"
got="$(sha256_of_range "${disk}2" "$imgsize")"
if [ "$want" = "$got" ]; then echo "VERIFIED: the card's emuMMC partition is identical to the image ($got)"; else die "MISMATCH image=$want card=$got"; fi
printf 'emummc partition starts at sector %d; emummc.ini sector = 0x%x\n' "$p2start" $((p2start + 0x8000))
udisksctl mount -b "${disk}1" >/dev/null 2>&1 || true
echo "Done. FAT32 partition: ${disk}1 (label SWITCHTEST)."
