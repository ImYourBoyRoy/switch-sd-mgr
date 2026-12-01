#!/usr/bin/env bash
set -Eeuo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
target="x86_64-unknown-linux-gnu"
stamp="$(date -u +%Y%m%dT%H%M%SZ)"
artifact_root="${1:-"$repo_root/build_portable/linux-$stamp"}"

case "$artifact_root" in
  "$repo_root"/build_portable/*) ;;
  *) printf 'Refusing output outside build_portable/: %s\n' "$artifact_root" >&2; exit 2 ;;
esac
if [[ -e "$artifact_root" ]]; then
  printf 'Output already exists; it will not be replaced: %s\n' "$artifact_root" >&2
  exit 2
fi

cd "$repo_root"
npm ci
npm run lint
npm run styles:check
npm run build
npm run tauri -- build --target "$target" --no-bundle -- --locked

target_dir="${CARGO_TARGET_DIR:-$repo_root/src-tauri/target}"
binary="$target_dir/$target/release/switch-sd-mgr"
if [[ ! -f "$binary" ]]; then
  printf 'The expected Linux executable was not produced: %s\n' "$binary" >&2
  exit 1
fi

mkdir -p "$artifact_root"
portable="$artifact_root/portable"
node scripts/package-portable.mjs --binary "$binary" --build-dir "$portable"
node scripts/verify-portable.mjs --build-dir "$portable" --binary "$binary"
chmod +x "$portable/Switch_SD_Manager"
archive="$artifact_root/Switch-SD-Manager_Linux_Portable.tar.gz"
tar -C "$portable" -czf "$archive" .
sha256sum "$archive" > "$archive.sha256"

printf 'Linux portable package: %s\n' "$archive"
cat "$archive.sha256"
