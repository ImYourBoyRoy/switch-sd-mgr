#!/usr/bin/env bash
# DEPRECATED: replaced by `switch-sd-mgr delta-apply` / `delta-undo` (Rust, same gates, all platforms). Kept until the Rust path has been used on a real card on each platform.
# Applies a delta file (switch-sd-mgr install --delta-out ...) to the emuMMC partition of a test card.
# The delta lists byte ranges with the hash of the bytes they replace. Nothing is written unless EVERY
# range still holds exactly those old bytes; an undo file is written and checked first; the card is
# read back and hashed afterwards. Applying the undo file with this same script restores the card.
# Safety: a USB disk with a partition labelled like the delta's target (for example SWITCHTEST), never
# one holding the main card's label; only the card's emuMMC partition (partition 2, type 0xe0).
# Usage: sudo bash apply-delta.sh <card-label-or-disk> DELTA [--undo-out FILE] [--yes]
set -euo pipefail
# shellcheck source=lib/cards.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/cards.sh"
target="${1:-}"; delta="${2:-}"; shift 2 || true
undo=""; confirm_flag=""
while [ $# -gt 0 ]; do
  case "$1" in
    --undo-out) undo="${2:-}"; shift 2 ;;
    --yes) confirm_flag="--yes"; shift ;;
    *) die "Unknown argument: $1" ;;
  esac
done
[ -n "$target" ] && [ -f "$delta" ] || die "Usage: sudo bash $0 <card-label-or-disk> DELTA [--undo-out FILE] [--yes]"
helper="$(dirname "${BASH_SOURCE[0]}")/apply-delta.py"
[ -f "$helper" ] || helper="/usr/local/lib/switch-sd-mgr/apply-delta.py"
[ -f "$helper" ] || die "apply-delta.py not found next to this script."
require_root
want_label="$(python3 -I "$helper" info "$delta" --field target.label)"
[ -n "$want_label" ] || die "Refusing: the delta does not name a card label (it was built for an image file)."
[ "$want_label" != "$MAIN_CARD_LABEL" ] || die "Refusing: the delta targets the main card's label."
disk="$(resolve_disk "$target")"
require_usb "$disk"
lsblk -no LABEL "$disk" | grep -qxF "$want_label" || die "Refusing: no partition labelled $want_label on $disk (the delta was built for that card)."
refuse_if_label_on_disk "$disk" "$MAIN_CARD_LABEL"
part="${disk}2"; [ -b "$part" ] || die "Refusing: $part not found."
[ "$(lsblk -no PARTTYPE "$part" | head -1)" = "0xe0" ] || die "Refusing: $part is not an emuMMC partition (type 0xe0)."
if findmnt -n -S "$part" >/dev/null 2>&1; then die "Refusing: $part is mounted."; fi
sysdir="/sys/class/block/$(basename "$part")"
start_sectors="$(cat "$sysdir/start")"; size_sectors="$(cat "$sysdir/size")"
window="$((start_sectors * 512)):$(((start_sectors + size_sectors) * 512))"
if [ -z "$undo" ]; then
  home="$(user_home)"; stamp="$(date -u +%Y%m%d-%H%M%S)"
  mkdir -p "$home/switch-sd-backups/deltas"
  chown "$(real_user)" "$home/switch-sd-backups/deltas" 2>/dev/null || true
  undo="$home/switch-sd-backups/deltas/undo-$stamp-$(basename "$delta")"
fi
[ ! -e "$undo" ] || die "Refusing: $undo already exists."
echo "Disk $disk  labels: $(lsblk -no LABEL "$disk" | tr '\n' ' ')| emuMMC partition $part (bytes $window)"
python3 -I "$helper" info "$delta"
echo "Undo file: $undo"
confirm APPLY "$confirm_flag"
python3 -I "$helper" apply "$delta" --device "$disk" --window "$window" --undo-out "$undo"
sync
echo "To restore the card:  sudo bash $0 $target $undo"
