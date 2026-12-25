# Update audit (latest refresh: 2026-12-19)

## 2026-12-19 refresh (owner: "perform all the updates")

- npm: every minor and patch release applied (vite 8.4.4, eslint 10.17, typescript-eslint 8.76, jsdom 31.3, lucide-react 1.94, `@tauri-apps/cli` 2.13.1 and others). `npm audit`: 0 vulnerabilities.
- Cargo: `cargo upgrade --incompatible` and `cargo update` (tauri 2.13.1, serde 1.0.230, tokio 1.54.2, zip 9.10, tracing 0.1.45 and the lockfile). **`serde_json` 1.0.154 had three advisories** (RUSTSEC-2026-0649, -0650 stack overflow on untrusted JSON, -0659), fixed by 1.0.157; `cargo audit` then showed only "unmaintained" notices, both cleared below.
- **Holds:** TypeScript stays on 6.x (`^6.0.3`, so nothing at 7 or above): `typescript-eslint` 8.76.0 still declares `typescript <6.1.0`. `walkdir` stays on 2.5.1: 3.0 (2026-12-07) is a complete rewrite that now walks with `openat`; it is used by the backup planner and the lab file capture, so it waits until a hardware backup and the lab scenarios have run on it.
- **Unmaintained notices, both cleared by removing the dependency, not by a version bump:** `chrono` (RUSTSEC-2026-0543, "all versions") is replaced by **`jiff` 1.1.1** (crates.io `max_stable_version`, 2026-12-09; the `serde` feature on). `jiff` was chosen over `time` 0.3.55 (already in the tree through tauri and zip) because the program formats local time for display and file names: `time`'s local offset lookup refuses to run in a multi-threaded program on Linux, `jiff` reads the system time zone safely, and its `Timestamp` also parses any RFC 3339 offset, RFC 2822 dates and serde. Every time is read and written through one module, `core/clock.rs`, which keeps the exact bytes that were saved before (RFC 3339 in UTC ending `+00:00` with 0, 3, 6 or 9 fraction digits for records, `Z` to the second for backup records, `YYYYMMDD-HHMMSS` for names) and has tests that old saved values (`Z`, `+00:00`, other offsets, fractions) still read and that a date alone or a time without an offset is still refused, as before. `fatfs` pulled `chrono` through its default `chrono` feature; it is now built with `default-features = false, features = ["std", "alloc"]` and gets the computer's own clock from `clock::fat_options()` so files written into a card's FAT volume keep their real times. `cargo tree -i chrono` finds nothing and `cargo audit` reports no advisory and no warning. `zbus_names`, `zvariant`, `zvariant_derive` (RUSTSEC-2026-0370, -0371, -0372) came only through `tauri-plugin-opener` on Linux and are gone with the removal of that plugin.

Read this section first. The sections after it keep the 2026-11-27 and 2026-11-30 audits as history; where they
disagree with this section (the Tauri Rust 2.12 hold, the `windows-sys` hold), this section wins.

## Current state (2026-12-01, owner-ordered full refresh)

Owner instruction: everything fully up to date, lockfiles and caches destroyed and regenerated, latest stable of every
direct dependency, no pre-releases. Method: `npx npm-check-updates --target latest`, `cargo upgrade --incompatible`,
registry peer-range checks (`npm view <pkg>@<ver> peerDependencies`), crates.io `max_stable_version`, GitHub release
indexes. No pre-release, alpha, beta or Tauri 3 tag was used.

### What was reset and regenerated

Deleted and regenerated: `package-lock.json`, `src-tauri/Cargo.lock`, `node_modules/`, `.vite/`, `dist/`,
`src-tauri/target/debug` (11 GB, rebuildable); the stray `pnpm-lock.yaml` was removed (npm is the package manager, one
lockfile only). The previous manifests and lockfiles are in `scratch/update-backup/2026-12-01-refresh/`. Kept: `build/`,
`build_portable/`, `scratch/`, `keys/`, release bundles and archives, user card and workspace data, the shared
`~/.cargo` registry and sccache, and the pnpm global store (other projects use them). `npm cache clean --force` was run.
There was no `src-tauri/target/release` and no `target/lab-ci` on this machine.

### Versions in use (direct dependencies)

| Area | Component | Before | Now | Note |
| --- | --- | --- | --- | --- |
| npm | `@tauri-apps/plugin-dialog` | 2.8.4 | 2.9.0 | matches the Rust crate (fixes the `tauri dev` mismatch warning) |
| npm | `lucide-react` | 1.84.0 | 1.85.0 | |
| npm | `@tauri-apps/api`, `@tauri-apps/cli` | 2.13.0 | 2.13.0 | current |
| npm | `@tauri-apps/plugin-opener` | removed 2026-12-19 | n/a | nothing used it (see the 2026-12-19 refresh) |
| npm | react, react-dom, vite, vitest, `@vitest/coverage-v8`, jsdom, `@vitejs/plugin-react`, `@testing-library/*`, `@types/react*`, `typescript-eslint`, `eslint-plugin-react-hooks` | current | current | latest stable already |
| npm | `typescript` | 6.0.3 | 6.0.3 | held, see below (7.0.2 exists) |
| npm | `eslint`, `@eslint/js` | 9.39.5 / 9.39.5 | 10.16.0 / 10.0.1 | major taken, see below |
| npm | `eslint-plugin-react`, `eslint-plugin-jsx-a11y` | 7.37.5 / 6.10.2 | removed | replaced by `@eslint-react/eslint-plugin` 5.30.7 and `eslint-plugin-jsx-a11y-x` 0.2.0 (both declare ESLint 10) |
| Cargo | `windows-sys` (Windows only) | 0.61 | 0.101 | major (see below) |
| Cargo | `tauri` / `tauri-build` / `tauri-plugin-dialog` / `-log` | 2.13.0 / 2.8.0 / 2.9.0 / 2.10.2 | same | all on crates.io `max_stable_version`; the npm side has the same minors |
| Cargo | every other direct crate | latest | latest | `cargo upgrade --incompatible` reported only `windows-sys` |
| Lock | transitive | 558 crates, 401 npm packages | | `target-lexicon` stays 0.13.5 because `cfg-expr` 0.20.11 pins `=0.13.5` (build-time only, not ours to override) |
| Toolchain | Rust | stable, `rust-version` 1.100 | 1.100.1 is the latest stable (2026-11-25) | minimum kept at 1.100 (the code and every dependency build on it; the toolchain file floats on `stable`) |
| Toolchain | Node / npm | `>=26`, CI `lts/*` | Node 26.14.0 is the newest LTS (local 26.13.1), npm 12.2.3 | engines `>=26` is right; Node 27 is alpha |
| CI | GitHub Actions | checkout v7, setup-node v7, upload v7, download v8, rust-cache v2, sbom-action v0 | + `attest-build-provenance` v3 -> v4 | v4 is a wrapper over `actions/attest` with the same inputs and permissions; latest tags checked with `gh api .../releases/latest` |

The Tauri 2.13 Rust hold from 2026-11-30 is lifted: `tauri-plugin-dialog` 2.9.0 resolves the `gtk-sys` 0.19 conflict.

### Holds (each with evidence)

- **TypeScript 7.0.2 (stay on 6.0.3, the newest 6.x).** The blocker is `typescript-eslint`, not Vite: `typescript-eslint`
  8.74.0 (latest stable), `@typescript-eslint/parser` and `eslint-plugin` declare `typescript >=4.8.4 <6.1.0`
  (checked with `npm view typescript-eslint@8.74.0 peerDependencies`; the only newer builds are `8.74.1-alpha.*` canaries).
  Vite 8.4.0 and Vitest 5.1.2 declare no `typescript` peer at all, so they do not block it. Re-check when
  `typescript-eslint` publishes a stable release whose range includes 7.
- **ESLint 10.16.0 and `@eslint/js` 10.0.1 (taken, 2026-12-01).** ESLint 9.39.5 is the `maintenance` line and npm flags it as no
  longer supported, so it was not kept. `eslint-plugin-react` 7.37.5 and `eslint-plugin-jsx-a11y` 6.10.2 declare ESLint 9 only
  (open upstream issues jsx-eslint/eslint-plugin-react#3977, #3970 and jsx-eslint/eslint-plugin-jsx-a11y#1075), so the lint
  config now uses two maintained plugins that declare `^10`: `@eslint-react/eslint-plugin` 5.30.7 (`dom-no-unsafe-target-blank`
  replaces `react/jsx-no-target-blank`) and `eslint-plugin-jsx-a11y-x` 0.2.0 (same rule names, same eleven rules). No peer
  overrides, no `--legacy-peer-deps`. Proof the rules fire: a scratch file with an `img` without `alt` and a clickable `div` is
  reported. ESLint 10's new recommended `no-useless-assignment` found one real case in `MySdView.tsx`, fixed.
- **Everything else:** no hold. `target-lexicon` (transitive) is pinned by `cfg-expr`, see the table.

### Majors taken in this refresh

`windows-sys` 0.61 -> 0.101 (Windows-only, `src/platform/windows.rs`, eight `use` lines). Upstream notes (windows-rs
release 101): raw bindings regenerated for Rust 2024; `windows`/`windows-sys` keep the previous metadata baseline; the
crate now needs Rust 1.85 (we are on 1.100). One code change was needed: `STORAGE_DEVICE_DESCRIPTOR.RemovableMedia` is now a byte (`u8`) instead of a `bool`, so `src/platform/windows.rs` reads it as `descriptor.RemovableMedia != 0` (same behaviour). It was found by the Windows compile gate (`make ci-windows`, target `x86_64-pc-windows-gnu`, which the build server has installed); after the fix the gate passes. The two warnings that gate prints (`unused import PathBuf` in `core/preflight.rs`, `unused variable uid` in `core/cardapply.rs`) exist only on the Windows target, do not come from this update, and are not errors there (clippy `-D warnings` is only run for Linux).

### Validation (2026-12-01)

Local (front end only, no local cargo build or test): `npx tsc --noEmit` clean, `npx eslint .` clean, `npm run styles:check` ok,
`npx vitest run` 36 files / 466 tests passed, `npm audit --omit=dev` 0 vulnerabilities.

Remote_Build slug `switch_sd_mgr`, `generic-make target=ci jobs=3` (job j-0432, warm cache, no purge): `cargo fmt --check`,
clippy with `-D warnings`, all Rust tests (765 library tests plus the binary and repository-policy suites, 0 failed), all 8 fake-card lab scenarios
(PASS), `npm ci` from the regenerated lockfile, typecheck, lint, styles and 36 front end test files: all passed. The job stayed
"running" after its last output line (the known stuck-job behaviour) and was cancelled with `rb job cancel`; the work had completed.
`make ci-windows` (job j-0435) passes after the `RemovableMedia` fix. `cargo audit --file src-tauri/Cargo.lock`: no
vulnerabilities, 4 "unmaintained" notices (`chrono` RUSTSEC-2026-0543, a direct dependency, and the transitive `zbus_names`,
`zvariant`, `zvariant_derive` from the Linux desktop stack); no fixed releases exist, so there is nothing to apply.
Not verified: a macOS build, the release workflow on GitHub (the `attest-build-provenance` v4 and other action tags run only there), a
real-hardware run, and the `tauri dev` GUI window (the dialog plugin warning is gone by version match, not by running it).

### Keeping it healthy (monthly routine, about 20 minutes)

1. Snapshot: copy `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` to
   `scratch/update-backup/<date>/`.
2. Check (read-only): `npx --yes npm-check-updates --target latest`, `cd src-tauri && cargo upgrade --incompatible --dry-run`,
   `cargo update --dry-run`, `npm audit --omit=dev`, `cargo audit --file src-tauri/Cargo.lock`, and the Tauri stable lines
   with `curl -s https://crates.io/api/v1/crates/tauri | grep max_stable_version` (never take a `3.0.0-alpha`).
3. Apply: `npx npm-check-updates --target latest --reject typescript -u && npm install`, then
   `cd src-tauri && cargo upgrade --incompatible && cargo update`. Keep the Tauri crates and the `@tauri-apps/*` packages
   on the same minor (`tauri`, `tauri-build`, plugins). Never use `--legacy-peer-deps`, overrides or a second lockfile.
4. Gate: `npx tsc --noEmit && npx eslint . && npm run styles:check && npx vitest run` locally, then `upload` and
   `generic-make target=ci jobs=3` on Remote_Build (warm cache; purge only the exact slug, only for a lockfile or
   toolchain change that needs it or a confirmed cache fault).
5. Re-check the hold first: `npm view typescript-eslint peerDependencies.typescript` (TypeScript 7 needs a range that includes 7).
   Any new lint plugin must declare the installed ESLint major in its peer range before it is added.
6. Record the date, the versions and any hold with its evidence here; update the version lines in `README.md`
   ("Verified toolchain") and the `Todos.md` freshness entry. Nothing is committed by the update run.


---

# History

Scope: this repository (Rust/Tauri backend in `src-tauri`, React front end, GitHub Actions, toolchain pins).
Evidence: official release channel and registries queried on the evidence date; nothing was modified by the audit.
Not in scope: the `scratch/` lab crates, `Reference/` and `reference_Scripts_from_other_project/` (not part of the product).

## Previous audit: toolchains (2026-11-27)

| Component | Pinned / installed | Latest stable | Class | Action |
| --- | --- | --- | --- | --- |
| Rust | 1.98.1 (`rust-toolchain.toml`, CI) | **1.100.0** (2026-11-09) | recommended-maintenance | move the pin to 1.100.0 (local, CI, builder) |
| Node | engines `>=24`, CI 24, local v26.13.1 | **26.13.1 LTS** (27 is alpha) | recommended-maintenance | engines `>=26`, CI 26 |
| npm | 12.2.3 | 12.2.3 | no-action | none |
| pnpm | 12.23.0 installed (project uses npm + `package-lock.json`) | 12.23.0 | no-action | none; no migration unless wanted |
| Tauri CLI | `^2.11.4` | 2.12.6 | recommended-maintenance | bump |

## Rust crates (direct)

Patch/minor (lockfile-compatible after the manifest floor is raised): tauri 2.11.5 -> 2.12.7, tauri-build 2.6.3 ->
2.7.6, tauri-plugin-opener 2.5.5 -> 2.7.3, tauri-plugin-log 2.9.1 -> 2.10.2, tauri-plugin-dialog 2.7.3 -> 2.8.4,
serde_json 1.0.151 -> 1.0.154, tokio 1.53.1 -> 1.54.1, reqwest 0.13.4 -> 0.13.5, clap 4.6.6 -> 4.6.10, walkdir
2.5.0 -> 2.5.1, anyhow 1.0.104 -> 1.0.105, thiserror 2.0.20 -> 2.0.21, wildmatch 2.6.1 -> 2.7.0, url 2.5.8 -> 2.5.9,
sha2 0.11.0 -> 0.11.2, fatfs 0.3.x -> 0.3.6. Already current: serde, chrono, tracing, tracing-subscriber,
futures-util, hex, urlencoding, semver.

Major / breaking (`major-migration`, one at a time, each with the full gate): zip 8.6 -> 9.8, scraper 0.27 -> 0.29,
the RustCrypto trio aes 0.8 -> 0.9, ctr 0.9 -> 0.10, xts-mode 0.5 -> 0.6 (must move together: shared `cipher`
traits), zstd 0.13 -> 0.14.

## Front end (direct)

Minor/patch: @tauri-apps/api 2.12.5, plugin-dialog 2.8.4, plugin-opener 2.7.3, react and react-dom 19.3.1,
@types/react 19.3.3, @types/react-dom 19.3.0, lucide-react 1.82.0, @testing-library/dom 10.4.2, @vitejs/plugin-react
6.3.0, vite 8.4.0, vitest 5.1.2, @vitest/coverage-v8 5.1.2, typescript-eslint 8.74.0.
Major: eslint 9 -> 10 with @eslint/js 10 (check every plugin's peer range first), jsdom 29 -> 31, typescript 6 -> 7.

## CI

actions/checkout v4 -> v7.0.1, actions/setup-node v4 -> v7.1.0, actions/upload-artifact v4 -> v7.0.2,
actions/download-artifact v4 -> v8.0.2 (artifact action majors must be upgraded together: upload and download share a
format), Swatinem/rust-cache v2 -> v2.9.3 (same major), dtolnay/rust-toolchain `@stable` -> keep `@master` style pin
with `toolchain: 1.100.0` (the toolchain input already pins). Dependabot only watches `github-actions`: add `cargo`
and `npm`.

## Batches and gates

1. Toolchain pins (Rust 1.100.0, Node 26) plus lockfile-compatible patch/minor updates of crates and packages.
2. Tauri family together (crate, build, plugins, JS API, CLI).
3. Majors, one per batch: zip 9; scraper 0.29; RustCrypto trio; zstd 0.14; eslint 10; jsdom 31; typescript 7.
4. CI actions majors.
Gate for every batch: `make ci` on the build server (fmt, clippy -D warnings, all Rust tests, typecheck, lint,
styles, front end tests). Rollback: the manifests and lockfiles are snapshotted before each batch
(`scratch/update-backup/`); nothing is committed.

## Limits

Compatibility of the majors with this code base is not established until the gate runs. `cargo update` was not run by
the audit. The `Reference/` and `reference_Scripts_from_other_project/` folders contain Python tooling that is not part
of the product.


## Previous applied batch (2026-11-27)

Every batch was gated on the build server with `make ci` (format, clippy `-D warnings`, 371 library tests, 6
repository-policy tests, front end typecheck, lint, styles, 23 front end tests); snapshots of the manifests and
lockfiles are in `scratch/update-backup/`.

| Batch | Result |
| --- | --- |
| A: Rust 1.100.0 pin, Node 26 (engines and CI), Tauri 2.12.7 family (crate, build, opener 2.7.3, log 2.10.2, dialog 2.8.4, CLI 2.12.6, JS API 2.12.5), all lockfile-compatible minor and patch updates (Rust and npm) | passed; one unused dependency (`tracing-subscriber`) removed |
| zip 8.6 -> 9.8.2 | passed; `ZipFile::name()` now returns a `Result`: one helper, `utils::entry_name`, maps a non-UTF-8 name to a marker every path check rejects |
| scraper 0.27 -> 0.29 | passed, no code change |
| aes 0.9.4, ctr 0.10.1, xts-mode 0.6.0 (RustCrypto `cipher` 0.5) | passed; three helpers (`aes128`, `aes_block`, `be_tweak`) replace the removed `generic_array` API; proven on real data (BIS XTS via `installed-titles`, NAX0 via `sd-ls --verify`, AES-CMAC via `save-verify --keys`, NCA header and CTR via `package-verify`) |
| zstd 0.13 -> 0.14.5 | passed, no code change |
| jsdom 29 -> 31.0.1 | passed |
| CI actions: checkout v7, setup-node v7, upload-artifact v7, download-artifact v8 (release notes read: none of the breaking changes touch this repository's use); Dependabot now also watches cargo and npm | YAML validated; cannot be exercised until the workflows run on GitHub |

### Deliberately not applied (blocked by the ecosystem, not by this project)

- TypeScript 7.0.2: `typescript-eslint` 8.74.0 declares `typescript >=4.8.4 <6.1.0`. Staying on 6.0.3 (the newest
  6.x). Revisit with the next `typescript-eslint` release.
- No peer-dependency overrides were used.

### Tool versions after this batch

Rust 1.100.0, Node 26.13.1 LTS, npm 12.2.3, pnpm 12.23.0 (installed, not used by the project).

## Clean resolution (2026-11-30, superseded by the 2026-12-01 section above)

The old `package-lock.json` and `src-tauri/Cargo.lock` were copied to
`scratch/update-backup/2026-11-30-linux-refresh/`, removed, and regenerated
from the current manifests and registries. These lockfiles remain required and
are committed; the release workflow uses `npm ci` and Cargo `--locked`.

| Area | Current resolution | Decision |
| --- | --- | --- |
| Rust toolchain | `rust-toolchain.toml` follows `stable`; `rust-version` remains 1.100. | No fixed patch pin. Rust 1.100.1 was available locally; the remote builder version will be recorded from the Linux build. |
| Tauri JavaScript API and CLI | 2.13.0 | Updated and kept within Tauri 2.x. Linux artifact build is the compatibility gate. |
| Tauri Rust crate/build | 2.12.7 / 2.7.6 | Held at the current resolvable versions. Tauri 2.13.0 was tried, but Cargo rejected the graph: it brings `gtk-sys` 0.19 through Tauri while `tauri-plugin-dialog` 2.8.4 brings `gtk-sys` 0.18; both link `gtk-3`. There is no newer stable dialog-plugin 2.x release. Switching Linux to the optional portal backend changes runtime behavior and was not assumed. Revisit when the stable plugin graph is compatible. |
| Other direct Rust updates | `zip` 9.9.0, `sha2` 0.11.3, `ssh2` 0.9.7. Other direct crates remain at the latest compatible versions recorded by Cargo. | Applied. Cargo resolved 589 packages, selecting the highest versions compatible with the declared Rust 1.100 minimum. |
| Front end | Tauri API/CLI 2.13.0, lucide-react 1.84.0; React 19.3.1, Vite 8.4.0, Vitest 5.1.2, TypeScript 6.0.3, jsdom 31.0.1, and the current plugin/tool versions. | Lockfile regenerated. ESLint 10 and TypeScript 7 remain ecosystem-blocked below. |
| Windows-only `windows-sys` | Lock resolves 0.61.2; crates.io has a 0.101 line. | Held: this is a breaking 0.x line change, and this checkpoint builds Linux only. Upgrade with a Windows compile gate. |
| GitHub Actions | Prior audit raised the workflow action families to their current major versions. | No additional action change in this refresh; the Linux artifact target is local/Remote_Build only and does not run or publish GitHub releases. |

### Compatibility holds

- **TypeScript 7:** `typescript-eslint` still caps supported TypeScript below
  6.1. Keep TypeScript 6.0.3 until that peer range advances.
- **Tauri Rust 2.13:** held for the GTK native-link conflict above; do not
  override the resolver or use an alpha dialog plugin to force the upgrade.
- **Windows system crate 0.101:** held until Windows-specific compilation can
  validate the breaking API change.

### Validation status for this refresh

Lock regeneration completed successfully for npm and Cargo after the Tauri
Rust hold was applied. No test suites were run for this build request. Linux
lint/style checks, the Linux release build, portable-package verification and
its SHA-256 will be recorded after the Remote_Build run. Windows and macOS are
outside this Linux-only checkpoint.

### Development tooling (2026-11-30)

The test and lab tooling lives in the project and adds no dependency: the lab commands (`lab-run`, `lab-files-*`, `lab-fixture-*`,
`lab-fake-card`) use crates already in the manifest (`walkdir`, `zip`, `sha2`, `hex`, `chrono`), the secret and privacy scan in
`src-tauri/tests/repo_policy.rs` is hand-written (no regex crate), and the build and test flow is the `Makefile` plus the Remote_Build
toolkit documented in `docs/TESTING.md`. They follow the same toolchain and crate versions as the rest of the project, so this audit's holds
apply to them unchanged.

## 2026-12-24: Rust 1.101

Rust 1.101.0 (2026-12-22) is the latest stable. The laptop and the Remote_Build server (`rustup update stable`, user level, no `sudo`) are on it; `rust-toolchain.toml` still follows `stable`; `rust-version` is now 1.101. GitHub's runner was already on 1.101, which is why a new clippy lint (`needless_borrows_for_generic_args`) showed up there first. `make ci` was run on the server with 1.101.0 to confirm nothing else changed.
