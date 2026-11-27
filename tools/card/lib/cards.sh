# shellcheck shell=bash
# Shared helpers for the card scripts in this folder. Source it; do not run it.
#
# Conventions every script follows (also enforced by scripts/tests/linux-scripts.test.mjs):
#   * A card is addressed by LABEL (or an explicit /dev node), never by a remembered letter:
#     device letters change whenever a card is replugged.
#   * Refuse anything that is not a USB disk, and anything holding the main card's label.
#   * Writes happen only after an explicit confirmation (typed word or --yes).
#   * No `iflag=direct` reads (the dd on some systems rejects them); hash with hash-device.py.
#   * Unmount by device node, never by mount-point path (paths can contain spaces).
#   * Never edit a script while it is running: bash reads scripts incrementally.

MAIN_CARD_LABEL="${MAIN_CARD_LABEL:-SWITCH SD}"

die() { echo "$*" >&2; exit 1; }

require_root() { [ "$(id -u)" -eq 0 ] || die "Run with sudo."; }
real_user() { echo "${SUDO_USER:-root}"; }
user_home() { getent passwd "$(real_user)" | cut -d: -f6; }

# disk_of /dev/sdX1 -> /dev/sdX (a whole disk is returned unchanged)
disk_of() {
  local parent
  parent="$(lsblk -no PKNAME "$1" 2>/dev/null | head -1)"
  if [ -n "$parent" ]; then echo "/dev/$parent"; else echo "$1"; fi
}

# resolve_partition ARG -> /dev node of the partition: ARG is a /dev node or a filesystem label.
resolve_partition() {
  case "$1" in
    /dev/*) [ -b "$1" ] || die "$1 is not a block device."; echo "$1" ;;
    *) findfs "LABEL=$1" 2>/dev/null || die "No partition labelled '$1' is attached." ;;
  esac
}

# resolve_disk ARG -> /dev node of the whole disk, from a /dev node or a partition label.
resolve_disk() {
  case "$1" in
    /dev/*) [ -b "$1" ] || die "$1 is not a block device."; disk_of "$1" ;;
    *) disk_of "$(resolve_partition "$1")" ;;
  esac
}

require_usb() { [ "$(lsblk -dno TRAN "$1")" = "usb" ] || die "Refusing: $1 is not a USB disk."; }

refuse_if_label_on_disk() {
  if lsblk -no LABEL "$1" | grep -qxF "$2"; then die "Refusing: $1 holds a partition labelled '$2'."; fi
}

# unmount_all DISK: unmount every mounted partition of DISK, by device node.
unmount_all() {
  local p
  for p in $(lsblk -lno NAME "$1" | tail -n +2); do
    if findmnt -n -S "/dev/$p" >/dev/null 2>&1; then echo "Unmounting /dev/$p"; umount "/dev/$p"; fi
  done
}

# confirm WORD [--yes]: ask the person to type WORD unless --yes was given.
confirm() {
  local word="$1" flag="${2:-}" answer
  [ "$flag" = "--yes" ] && return 0
  read -r -p "Type $word to continue: " answer
  [ "$answer" = "$word" ] || die "Cancelled."
}

# sha256_of_range FILE_OR_DEVICE [BYTES]: hex digest of the first BYTES bytes (whole file if omitted).
sha256_of_range() {
  local helper
  helper="$(dirname "${BASH_SOURCE[0]}")/../hash-device.py"
  [ -f "$helper" ] || helper="/usr/local/lib/switch-sd-mgr/hash-device.py"
  python3 -I "$helper" "$@" | cut -d' ' -f1
}
