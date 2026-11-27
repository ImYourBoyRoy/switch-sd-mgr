#!/usr/bin/env bash
# ./scripts/build.sh
# Build a public-defaults portable workspace on macOS/Linux: bash scripts/build.sh
# [--mode build|clean|smoke|purge]. Outputs ./build_portable; existing output is
# never removed. Move old packages aside explicitly. No personal seeds are read.
# Cargo metadata resolves the exact target directory; Tauri builds the active host.
set -Eeuo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
BUILD_DIR="$REPO_ROOT/build_portable"
MODE=build
while [[ $# -gt 0 ]]; do
    case "$1" in
        -h|--help)
            echo 'Usage: bash scripts/build.sh [--mode build|clean|smoke|purge]'
            echo 'Move existing build_portable aside explicitly; recursive purge is disabled.'
            exit 0 ;;
        -m|--mode)
            [[ $# -ge 2 ]] || { echo 'Missing --mode value' >&2; exit 1; }
            MODE="$2"; shift 2 ;;
        *) echo "Unknown option: $1" >&2; exit 1 ;;
    esac
done
case "$MODE" in
    Build|build) MODE=build ;;
    Clean|clean) MODE=clean ;;
    Smoke|smoke) MODE=smoke ;;
    Purge|purge) echo "Automatic purge is disabled. Review and remove '$BUILD_DIR' manually." >&2; exit 1 ;;
    *) echo "Unknown mode: $MODE" >&2; exit 1 ;;
esac
[[ ! -e "$BUILD_DIR" && ! -L "$BUILD_DIR" ]] || { echo "Refusing existing output: $BUILD_DIR" >&2; exit 1; }
cd "$REPO_ROOT"
METADATA="$(cargo metadata --manifest-path src-tauri/Cargo.toml --format-version 1 --no-deps --locked)"
TARGET_DIR="$(printf '%s' "$METADATA" | node --input-type=module -e 'import fs from "node:fs"; console.log(JSON.parse(fs.readFileSync(0, "utf8")).target_directory)')"
RUST_VERSION="$(rustc -vV)"
TARGET="$(printf '%s\n' "$RUST_VERSION" | sed -n 's/^host: //p')"
[[ -n "$TARGET" ]] || { echo 'Missing Rust host triple' >&2; exit 1; }
BINARY="$TARGET_DIR/$TARGET/release/switch-sd-mgr"
case "$TARGET" in *-windows-*) BINARY="$BINARY.exe" ;; esac
if [[ "$MODE" = clean ]]; then cargo clean --manifest-path src-tauri/Cargo.toml; fi
npm run tauri -- build --target "$TARGET" --no-bundle -- --locked
[[ -f "$BINARY" ]] || { echo "Exact target binary missing: $BINARY" >&2; exit 1; }
node "$SCRIPT_DIR/package-portable.mjs" --repo-root "$REPO_ROOT" --binary "$BINARY" --build-dir "$BUILD_DIR"
if [[ "$MODE" = smoke ]]; then
    node "$SCRIPT_DIR/verify-portable.mjs" --build-dir "$BUILD_DIR" --binary "$BINARY"
fi
echo "[SUCCESS] Public-defaults portable workspace created at $BUILD_DIR"
