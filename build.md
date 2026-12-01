# ./build.md
# Standalone Compilation & Developer Operations Guide

This document is the operational companion to [README.md](README.md). It describes the reproducible Node, Rust, Tauri, and portable packaging workflow for Switch SD Manager.

## Default maintainer workflow

Build and test on the remote build server as described in [AGENTS.md](AGENTS.md):

```bash
python -m remote_build upload <slug> <repo>
python -m remote_build rb task run <slug> generic-make --param target=ci --param jobs=3 --wait
```

The generic-make CI target runs formatting, Clippy, Rust tests, and frontend
checks. It does not collect portable release packages. Actual multi-platform
release packages are assembled by the reviewed release workflow in
.github/workflows/release.yml; do not treat a CI-only task as a release build.
For an owner-requested Linux-only artifact, `make portable-linux` runs the
Linux release build and portable-package verification without running test
suites or publishing a release. It writes a unique directory under
`build_portable/linux-<UTC timestamp>/`, with the archive and `.sha256` file.
On Remote_Build, fetch that exact archive from
`/srv/2tb/projects/switch_sd_mgr/src/build_portable/` with the documented
`scp` route and store the local copy under `build_portable/`.
The current toolchain policy is in rust-toolchain.toml, package manifests, and
docs/UPDATE_AUDIT.md.

## Build-cache and temporary-file lifecycle

Reuse the warm remote cache for ordinary edits. A cold build is for
toolchain/lockfile changes, a confirmed cache fault, the configured
age/high-water threshold, or release acceptance. Purge only the exact
project-slug target through Remote_Build's guarded cache policy, after
required artifacts have been verified. Do not use Run-Tests.ps1 -FullClean,
scripts/build.sh --mode clean, scripts/build.ps1 -Mode Clean, cargo clean, or
a global temporary-directory purge as routine maintenance.

Old local src-tauri/target/debug contents are generated compiler and test
outputs, but stop related processes and verify any needed artifacts before
removing them. Preserve /build, /build_portable, /scratch, keys, user card data,
and already assembled portable packages. Generic cache cleanup must not
remove release bundles or archives.

## Local development

Use npm run dev for browser UI work. A native Tauri dev window is a manual
interactive QA exception; close it when the walkthrough is complete. The
frontend-only npm run build does not compile or package the Rust application.

## Portable release pipeline

All release paths use scripts/package-portable.mjs as the single assembler.
It receives an exact compiled target binary, reads only the six reviewed JSON
inputs in configs/, creates empty workspace directories, and generates an
empty configs/manifest.lock. It never copies private build seeds, custom
content or installed state. Existing output is refused, not deleted; move an
old build_portable/ aside explicitly before rebuilding.

The Windows CI artifact is a ZIP; macOS/Linux artifacts are tarballs. Installer
bundles remain disabled by design.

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
