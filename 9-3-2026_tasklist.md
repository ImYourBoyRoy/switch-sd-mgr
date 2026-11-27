# Switch SD Manager — 2026-09-03 Task List

**Implementation status (2026-09-04):** P0 security, transactional installation, portable packaging, CLI, dependency modernization, and the majority of P1 quality gates are implemented and locally verified. Remaining release blockers are final semantic CSS/CSP cleanup, broader integration/coverage tests, cross-platform artifact/manual QA, and formal disposition of upstream GTK/GLib advisories.

## Audit scope and release rule

- [ ] Treat the current working tree as **not release-ready** until all P0/P1 tasks below are complete.
- [ ] Audit and reconcile all uncommitted and untracked files before release work begins.
- [x] Do not include unrelated or duplicate tasks in this list.
- [x] **Accepted behavior:** wiping the existing firmware directory before a firmware download is intentionally excluded from this task list and does not need to be changed.

## P0 — Security and release blockers

### Safe archive and path handling

- [x] Replace the lexical ZIP-slip check in `src-tauri/src/core/archive.rs` with component-aware path validation.
  - Reject absolute paths, drive-qualified paths, and `ParentDir` components.
  - Use enclosed-name validation where supported.
  - Canonicalize or otherwise verify every final path remains inside the intended destination root.
  - Add malicious archive tests for `../`, nested traversal, absolute Windows paths, and mixed separators.
- [x] Validate `new_name` in `ArchiveHandler::install_single_file` as a filename only.
- [x] Harden `resolve_manifest_path` so manifests can never resolve to arbitrary absolute paths.
  - Store and accept normalized paths relative to the active SD root.
  - Reject unknown absolute paths and traversal components.
  - Validate containment before every delete, copy, extract, or configuration operation.
- [x] Harden all workspace, config, payload, sysmodule, backup, and target-path resolution through one shared containment utility.
- [x] Validate sysmodule title IDs before joining them to `atmosphere/contents`.
- [x] Remove PowerShell string interpolation for eject operations or safely pass the target as an argument after strict drive-path validation.

### Transactional update installation

- [x] Redesign normal update installation around a staging directory and atomic commit/swap.
- [x] Preserve the previous source installation and manifest until download, extraction, configuration application, and verification succeed.
- [x] Implement rollback for extraction, configuration, manifest, and payload-mirroring failures.
- [x] Make manifest writes atomic and propagate all save errors.
- [x] Make partial-install cleanup report failures instead of silently ignoring deletion errors.
- [ ] Add integration tests for failed download, malformed archive, failed config application, failed manifest write, and interrupted replacement.

### Release packaging

- [x] Create one canonical portable packaging implementation shared by local PowerShell, Unix, and CI release workflows.
- [x] Ensure the Windows portable ZIP contains the executable plus the required `configs`, `Custom_stuff`, `SD`, and `RCMLoader` workspace structure.
- [ ] Ensure macOS/Linux release artifacts receive the required seed resources or clearly document their first-run initialization behavior.
- [x] Stop packaging the active developer `configs` directory as release seed data.
- [x] Use a clean, immutable release-seed directory and scrub manifests, caches, local settings, credentials, and user-specific data before packaging.
- [x] Test each generated artifact from a fresh extraction/install location with a different current working directory.
- [x] Launch the built artifact in CI and verify it can initialize, locate its workspace, and load clean configuration.
- [x] Reconcile `bundle.active`, workflow `--bundles` arguments, portable packaging, installer output, and release documentation.

### Tauri security boundary

- [x] Replace `csp: null` with a strict production CSP appropriate for the bundled React application.
- [x] Remove unrestricted `fs:read-all` and `fs:write-all` permissions.
- [x] Define narrowly scoped filesystem capabilities for the selected workspace and explicitly required paths.
- [x] Review every exposed Tauri command as an untrusted-input boundary.
- [ ] Add security tests proving commands cannot read, write, delete, or extract outside approved roots.
- [x] Review the application identifier and legacy `sd-updater` naming before the next signed release.

### SSH security

- [x] Add SSH host-key verification using known-hosts or explicit fingerprint confirmation.
- [x] Add connection, authentication, read, write, upload, and download timeouts.
- [x] Restrict ordinary remote operations to the configured remote SD root.
- [x] Add explicit advanced-mode handling if unrestricted remote paths are genuinely required.
- [ ] Add tests for remote traversal, invalid paths, host-key mismatch, timeout, and authentication failure.

## P1 — Correctness and reliability

### Downloader and source trust

- [x] Make `reqwest::Client` construction return an error instead of calling `unwrap()`.
- [x] Implement configured request timeouts, retry counts, and backoff behavior.
- [x] Add download size limits, temporary-file cleanup, cancellation support, and safe replacement behavior.
- [x] Validate download URLs and enforce HTTPS plus an approved-host policy where appropriate.
- [x] Verify expected hashes or signatures before installing downloaded assets.
- [x] Replace string-based version comparisons with a semantic/firmware version parser.
- [x] Make prerelease and release selection deterministic instead of assuming the first API result is correct.
- [x] Distinguish “up to date,” “not installed,” “unresolvable,” and “source check failed” states accurately.
- [x] Add source metadata validation for IDs, URLs, repository names, types, duplicates, and supported providers.

### Cache and progress state

- [x] Centralize update-cache invalidation after source edits, imports, restores, reorder operations, target changes, manifest changes, and workspace wipes.
- [x] Key cached results by source configuration and resolved target paths, or invalidate them through a monotonic workspace revision.
- [x] Confirm all backend progress events update the frontend `ProgressPanel` state, not only the log stream.
- [x] Fix stale React hook closures and add lint rules capable of detecting dependency-array problems.
- [x] Remove or correct ineffective dynamic imports reported by Vite.

### CLI behavior

- [x] Make `check --id` actually filter by the requested source ID.
- [x] Return nonzero exit codes for check, list, sync, and update failures.
- [x] Use executable-relative or explicitly configured workspace paths instead of the current working directory alone.
- [x] Reconcile CLI `--all` behavior with the UI’s install-all behavior.
- [x] Add machine-readable JSON output and stable exit-code documentation.
- [x] Add CLI smoke tests that run from outside the repository directory.

### Cross-platform behavior

- [x] Replace Windows-specific path concatenation in `RemoteView.tsx` with platform-aware path handling.
- [ ] Test Windows, macOS, and Linux path resolution, removable-drive detection, ejection, local staging, SSH transfers, and release startup.
- [ ] Audit all platform-specific shell commands for availability, quoting, hidden-window behavior, and failure reporting.

### Backups and restore

- [x] Restrict backup restore entries to approved SD subtrees and protect Nintendo, emuMMC, and other user data by default.
- [x] Add restore preview, conflict policy, explicit overwrite confirmation, and rollback behavior.
- [x] Make backup creation atomic and ensure parent directories exist before writing archives.
- [x] Prevent timestamp collisions from overwriting an existing backup.

### Utilities and user-facing claims

- [x] Rename storage benchmarking claims so the feature does not imply that a buffered benchmark proves physical authenticity.
- [x] Make the DNS/telemetry diagnostic distinguish blocked, reachable, DNS failure, and inconclusive states.
- [x] Parse hosts files structurally instead of using substring matching.
- [x] Version and document BIOS hash sources and expected catalog freshness.
- [x] Move long-running filesystem scans, backups, restores, and benchmarks off the async runtime/UI path.

## P1 — Restore trustworthy quality gates

- [x] Replace the stale Svelte `npm run check` command with the actual React/Vite type-check and project validation flow.
- [x] Remove, repair, or merge the obsolete `scripts/test.ps1` so no test entry point references `data/sources.json`.
- [ ] Add a real frontend test command using Vitest and add tests for hooks, update planning, cache invalidation, progress events, and path-sensitive UI behavior.
- [ ] Add Rust unit and integration tests for archive safety, path containment, manifest migration, downloader selection, configuration writes, and rollback.
- [x] Add ESLint or the project’s chosen equivalent for React, hooks, accessibility, and TypeScript quality checks.
- [x] Add formatting and whitespace checks; make `git diff --check` clean before release.
- [x] Make test scripts use `npm ci` rather than mutating the lockfile with `npm install`.
- [x] Add release-artifact tests to CI rather than relying only on directory-existence smoke tests.
- [x] Add security scanning for npm and Cargo dependencies with current registry data.
- [ ] Add coverage reporting and define minimum coverage for security-critical modules.

## P1 — CI/CD and publishing safety

- [x] Make CI run typecheck, frontend build, frontend tests, Rust check, Clippy, Rust tests, packaging, and artifact smoke tests.
- [x] Make CI execute the same canonical packaging path used by releases.
- [x] Align Node versions across `package.json`, CI, documentation, and local tooling.
- [x] Pin GitHub Actions to trusted commit SHAs or document an approved action-update policy.
- [x] Add a clean-tree check to publishing scripts.
- [x] Replace `git add -A` in release publishing with an explicit allowlist or require an intentional override.
- [x] Prevent scratch files, local settings, ignored build state, and unreviewed files from entering release commits.
- [x] Make publishing fail if version metadata, lockfiles, README, Tauri config, and Cargo metadata disagree.
- [x] Require release artifacts to pass extraction, startup, workspace initialization, and version checks before upload.

## Dependency and toolchain modernization

### JavaScript/TypeScript packages

- [x] Inventory direct, transitive, optional, and build-time dependencies from `package.json` and `package-lock.json`.
- [x] Upgrade all compatible packages to the latest stable versions after the security and test changes are in place.
- [x] Review the latest React, React DOM, Tauri JavaScript API, Tauri CLI, Tauri plugins, Vite, React Vite plugin, Lucide, TypeScript, and Vitest releases.
- [x] Evaluate TypeScript 7 as a deliberate migration rather than an automatic update.
- [x] Evaluate Vitest 5 with the required Vite and Node compatibility before adopting it.
- [x] Remove unused dependencies and add missing dependencies explicitly rather than relying on undeclared transitive packages.
- [x] Confirm lifecycle-script configuration uses supported npm behavior; review the nonstandard `allowScripts` field.
- [x] Regenerate and review `package-lock.json` using reproducible installs.

### Rust and Tauri components

- [x] Confirm and enforce Rust 2024 edition across all Cargo packages.
- [x] Add or update `rust-toolchain.toml` to the selected supported stable toolchain and required targets/components.
- [x] Upgrade Tauri, Tauri build, Tauri plugins, reqwest, Tokio, Serde, Clap, ZIP, SSH2, scraper, and all other direct dependencies to current stable compatible releases.
- [x] Review every transitive dependency update for breaking changes, native-library impact, licensing, and cross-platform behavior.
- [x] Replace unsafe broad Cargo `>=` requirements with a deliberate compatible-version policy.
- [x] Run `cargo update` only in a dedicated dependency-upgrade change and review the complete lockfile diff.
- [x] Run `cargo check`, strict Clippy, Rust tests, release builds, and platform-target builds after upgrades.
- [x] Add `cargo audit` or an equivalent current vulnerability scan to CI.
- [x] Verify rustls/OpenSSL behavior, SSH2 native dependencies, ZIP support, WebView dependencies, and Linux/macOS/Windows packaging after the upgrade.
- [x] Document verified versions, toolchain requirements, compatibility decisions, and known exceptions.

### Runtime and documentation alignment

- [x] Choose one supported Node runtime policy and apply it consistently to `package.json`, CI, docs, and developer setup.
- [x] Synchronize project version metadata across package files, Cargo files, Tauri config, README, lockfiles, and release scripts.
- [x] Update README commands, verified outputs, package versions, release artifacts, screenshots, and first-run behavior.
- [x] Add the missing license file or remove the broken README link after confirming the intended license.
- [x] Update project `MEMORY.md` with architecture changes, verified versions, validation results, security decisions, and next-session handoff.

## Maintainability and architecture

- [ ] Complete the semantic split of `src/App.css` into token, base, layout, component, and page styles while preserving one global entry point. (Mechanical segmentation, tokens, base, and size/import checks are complete; domain ownership migration remains.)
- [x] Reduce oversized views such as `UtilitiesView.tsx` into focused components and service hooks.
- [ ] Continue decomposing `src-tauri/src/lib.rs` so orchestration, commands, update planning, and installation are independently testable.
- [x] Remove duplicated shell/build logic between PowerShell and Unix scripts or generate both from one shared implementation.
- [x] Remove dead Tinfoil-era configuration and references after confirming migration compatibility.
- [x] Enforce required source-file headers and consistent formatting in all new and modified modules.
- [x] Add architecture documentation for workspace resolution, update transactions, IPC security, release packaging, and cross-platform path rules.

## Final acceptance gate

- [x] `npm run check` or its replacement passes.
- [x] Frontend typecheck, lint, tests, and production build pass.
- [x] Rust 2024 check, strict Clippy, tests, audit, and release builds pass.
- [ ] Windows, macOS, and Linux artifacts are generated from the same packaging contract.
- [x] Extracted artifacts start successfully outside the repository directory.
- [x] Archive/path traversal tests pass.
- [x] Failed updates preserve the previous working installation.
- [x] SSH host identity verification is enforced.
- [ ] Tauri CSP and filesystem permissions pass the final security review. (CSP and capabilities are hardened; command-boundary security tests and inline-style removal remain.)
- [x] No unreviewed files are staged by publishing automation.
- [x] README, version metadata, CI, scripts, and project memory agree with the verified implementation.
- [ ] Manual runtime QA passes for dashboard, sources, updates, configs, firmware, utilities, SSH, logs, removable storage, and cross-platform path handling.
