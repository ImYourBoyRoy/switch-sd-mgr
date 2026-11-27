# ./build.md
# Standalone Compilation & Developer Operations Guide

This document is the operational companion to [README.md](README.md). It describes the reproducible Node, Rust, Tauri, and portable packaging workflow for Switch SD Manager.

## Prerequisites

- Node.js `>=24` and npm. The repository uses `npm ci` for reproducible installs.
- Rust `1.98.1` with `rustfmt` and `clippy`; `rust-toolchain.toml` pins the channel.
- Tauri desktop prerequisites for the host platform. On Debian/Ubuntu, install the WebKitGTK/GTK development packages documented by the current Tauri guide before building.

Linux example:

```bash
sudo apt-get update
sudo apt-get install -y libgtk-3-dev libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf
```

## Local development

```bash
npm ci
npm run tauri dev
```

The frontend-only build is `npm run build`. Do not treat it as a release check; it does not compile or package the Rust desktop application.

## Quality gate

Run the full Windows gate from the repository root:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\Run-Tests.ps1
```

For a clean dependency/cache run:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\Run-Tests.ps1 -FullClean
```

The gate runs Rust formatting/check/Clippy/tests, frontend typecheck/lint/tests/build, stylesheet checks, npm/Cargo audits, metadata consistency, and the production portable smoke build. `cargo audit` can report non-fatal upstream GTK/GLib maintenance advisories from Tauri's native dependency graph; review the output rather than treating it as zero advisories.

## Portable release pipeline

All release paths use `scripts/package-portable.mjs` as the single assembler. It receives an exact compiled target binary, reads only the six reviewed JSON inputs in `configs/`, creates empty workspace directories, and generates an empty `configs/manifest.lock`. It never copies private build seeds, custom content or installed state. Existing output is refused, not deleted; move old `build_portable/` aside explicitly before rebuilding.

### Windows

```powershell
.\scripts\build.ps1
.\scripts\build.ps1 -Mode Clean
.\scripts\build.ps1 -Mode Smoke
```

### macOS/Linux

```bash
chmod +x ./scripts/build.sh
./scripts/build.sh
./scripts/build.sh --mode clean
./scripts/build.sh --mode smoke
```

`Smoke` launches the packaged executable from the OS temporary directory with `--help`, `--version`, and `doctor --json`, then checks the fresh workspace layout. The Windows CI artifact is a ZIP; macOS/Linux artifacts are tarballs. Installer bundles remain disabled by design.

### Direct packaging and verification

```powershell
node .\scripts\package-portable.mjs --binary .\src-tauri\target\release\switch-sd-mgr.exe --build-dir .\build_portable
node .\scripts\verify-portable.mjs --build-dir .\build_portable
```

The binary name is `switch-sd-mgr.exe` on Windows and `switch-sd-mgr` on Unix before packaging; the portable names are `Switch_SD_Manager.exe` and `Switch_SD_Manager`.

## CI/release contract

`.github/workflows/release.yml` runs dependency audits, metadata checks, frontend checks, Rust checks, Tauri builds, canonical packaging, artifact verification, and then uploads exactly one artifact per platform. `--verify-tag` prevents a release job from publishing an artifact under an unexpected tag. `.github/dependabot.yml` keeps GitHub Action references current; action updates are reviewed under `.github/workflows/README.md`.

## CLI smoke testing

The packaged CLI is intentionally tested outside the repository working directory. For a manual run:

```powershell
Push-Location $env:TEMP
try { & 'C:\path\to\build_portable\Switch_SD_Manager.exe' doctor --json }
finally { Pop-Location }
```

Use `--workspace <PATH>` when the executable is not beside the portable workspace. See the CLI table in [README.md](README.md) for commands, JSON behavior, and exit codes.

## Testing against a fake SD card

Never test card-level features on a real console card. `node scripts/make-fake-sd.mjs` builds three throwaway cards (`virgin`, `ready`, `messy`) in the OS temp folder, each with a `.fake-sd.json` marker that supplies the filesystem and size the preflight would otherwise read from the OS. Scan one with `cargo run --manifest-path src-tauri/Cargo.toml -- preflight --path <folder>`, or point Settings > SD Target at it and open Utilities > SD Preflight. The scan is read-only, and `node scripts/make-fake-sd.mjs --clean` removes the fake cards. The Rust unit tests in `src-tauri/src/core/preflight.rs` build their own fake disks and inject the volume probe, so `cargo test` never touches a real card.

## Verified deterministic output

```text
node .\scripts\check-release-metadata.mjs
{"status":"ok","version":"7.0.0"}
```

The exact portable smoke JSON includes the machine-specific absolute build path, so the verifier is the source of truth for that path while the final `status`, executable, seed directories, and required files are stable.
