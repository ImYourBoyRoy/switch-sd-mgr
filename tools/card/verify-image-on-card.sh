#!/usr/bin/env bash
# Read-only: compares an emuMMC image with the emuMMC partition (partition 2) of a card, byte for byte
# (by SHA-256). Needs read access to the card (the udev rule in this folder grants it); no root needed.
# Usage: bash verify-image-on-card.sh <disk-or-label> /path/to/emummc-image.img
set -euo pipefail
# shellcheck source=lib/cards.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/cards.sh"
target="${1:-}"; img="${2:-}"
[ -n "$target" ] && [ -f "$img" ] || die "Usage: bash $0 <disk-or-label> image.img"
disk="$(resolve_disk "$target")"; part="${disk}2"; [ -b "$part" ] || die "$part not found."
size="$(stat -c %s "$img")"
echo "Hashing the image ($size bytes) ..."; want="$(sha256_of_range "$img")"
echo "Hashing $part ...";                     got="$(sha256_of_range "$part" "$size")"
if [ "$want" = "$got" ]; then echo "VERIFIED: $part is identical to the image ($got)"; else die "MISMATCH image=$want card=$got"; fi
