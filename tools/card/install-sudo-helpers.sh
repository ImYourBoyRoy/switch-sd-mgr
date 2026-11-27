#!/usr/bin/env bash
# One-time setup so the toolkit can run the four root-needed card scripts without a password prompt.
# It installs root-owned copies in /usr/local/sbin (a normal user cannot edit them) plus their shared
# library, and allows the invoking user to run exactly those commands through sudo, nothing else.
# Each script still refuses anything that is not the right kind of USB card.
# Remove again with:  sudo bash install-sudo-helpers.sh --remove
set -euo pipefail
[ "$(id -u)" -eq 0 ] || { echo "Run with sudo."; exit 1; }
user="${SUDO_USER:?run through sudo from your own account}"
here="$(cd "$(dirname "$0")" && pwd)"
libdir=/usr/local/lib/switch-sd-mgr
rule=/etc/sudoers.d/switch-sd-mgr
names=(repair-sd-fat prepare-testsd patch-card-boot-regions apply-delta)
if [ "${1:-}" = "--remove" ]; then
  for n in "${names[@]}"; do rm -f "/usr/local/sbin/switch-sd-mgr-$n"; done
  rm -f "$libdir/lib/cards.sh" "$libdir/hash-device.py" "$libdir/apply-delta.py" "$rule"
  rmdir "$libdir/lib" "$libdir" 2>/dev/null || true
  echo "Removed."; exit 0
fi
install -d -o root -g root -m 0755 "$libdir/lib"
install -o root -g root -m 0644 "$here/lib/cards.sh" "$libdir/lib/cards.sh"
install -o root -g root -m 0644 "$here/hash-device.py" "$libdir/hash-device.py"
install -o root -g root -m 0644 "$here/apply-delta.py" "$libdir/apply-delta.py"
list=""
for n in "${names[@]}"; do
  sed "s#\$(dirname \"\${BASH_SOURCE\[0\]}\")/lib/cards.sh#$libdir/lib/cards.sh#" "$here/$n.sh" > "/usr/local/sbin/switch-sd-mgr-$n"
  chown root:root "/usr/local/sbin/switch-sd-mgr-$n"; chmod 0755 "/usr/local/sbin/switch-sd-mgr-$n"
  list="${list:+$list, }/usr/local/sbin/switch-sd-mgr-$n"
done
tmp="$(mktemp)"; printf '%s ALL=(root) NOPASSWD: %s\n' "$user" "$list" > "$tmp"
visudo -cf "$tmp" >/dev/null || { echo "sudoers rule failed validation; nothing installed"; rm -f "$tmp"; exit 1; }
install -o root -g root -m 0440 "$tmp" "$rule"; rm -f "$tmp"
echo "Installed. Without a password you can now run, for example:"
for n in "${names[@]}"; do echo "  sudo /usr/local/sbin/switch-sd-mgr-$n ..."; done
