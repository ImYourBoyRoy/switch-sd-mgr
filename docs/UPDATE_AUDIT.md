# Update audit (latest refresh: 2026-11-30)

The sections below retain the 2026-11-27 audit as historical evidence. The
current clean lockfile resolution and the compatibility holds from the
2026-11-30 refresh are recorded at the end of this document.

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

- ESLint 10 and `@eslint/js` 10: `eslint-plugin-react` 7.37.5 and `eslint-plugin-jsx-a11y` 6.10.2 declare support up to
  ESLint 9 only. Staying on 9.39.5 (the newest 9.x). Revisit when both plugins publish ESLint 10 support.
- TypeScript 7.0.2: `typescript-eslint` 8.74.0 declares `typescript >=4.8.4 <6.1.0`. Staying on 6.0.3 (the newest
  6.x). Revisit with the next `typescript-eslint` release.
- No peer-dependency overrides were used.

### Tool versions after this batch

Rust 1.100.0, Node 26.13.1 LTS, npm 12.2.3, pnpm 12.23.0 (installed, not used by the project).

## Current clean resolution (2026-11-30)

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

- **ESLint 10 / `@eslint/js` 10:** `eslint-plugin-react` and
  `eslint-plugin-jsx-a11y` still declare support only through ESLint 9. Keep
  ESLint 9.39.5 until both plugins support 10.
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
