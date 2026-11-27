#!/usr/bin/env bash
# Makes a working copy of an image (sparse where possible) and proves the copy identical to the source.
# Never overwrites; checks free space first; the copy is owner-only. The source is only read.
# If SRC.sha256 exists its first field is used as the expected hash, otherwise the source is hashed.
# Usage: bash copy-image-verified.sh /path/to/source.img /path/to/copy.img
set -euo pipefail
# shellcheck source=lib/cards.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/cards.sh"
src="${1:-}"; dst="${2:-}"
[ -f "$src" ] && [ -n "$dst" ] || die "Usage: bash $0 source.img copy.img"
[ ! -e "$dst" ] || die "Refusing: $dst already exists."
size="$(stat -c %s "$src")"
avail="$(df --output=avail -B1 "$(dirname "$dst")" | tail -1)"
[ "$avail" -gt $((size + 2147483648)) ] || die "Not enough free space for $size bytes plus 2 GiB of headroom."
echo "Copying $size bytes ..."
cp --sparse=always "$src" "$dst"; chmod 600 "$dst"
if [ -f "$src.sha256" ]; then want="$(awk '{print $1}' "$src.sha256" | head -1)"; else want="$(sha256_of_range "$src")"; fi
got="$(sha256_of_range "$dst")"
if [ "$want" = "$got" ]; then echo "COPY VERIFIED identical to the source ($got)"; else rm -f "$dst"; die "MISMATCH want=$want got=$got (copy removed)"; fi
