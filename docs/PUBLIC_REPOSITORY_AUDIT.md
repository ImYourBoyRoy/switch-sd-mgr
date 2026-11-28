# Repository completeness review — 2026-11-25

> **Note, 2026-11-27: this is a snapshot.** The findings below describe the repository on 2026-11-25 and are kept unchanged.
> What changed since, so nobody reads them as current:
>
> - Publication: not re-assessed in this note; the section below describes the 2026-11-25 state only.
> - Dependencies and toolchain: everything was updated on 2026-11-27 and gated on the build server (Rust 1.100.0, Node 26,
>   the Tauri 2.12 family, zip 9, the RustCrypto trio, zstd 0.14 and more; see `UPDATE_AUDIT.md`). The Cargo audit counts
>   quoted below (29 vulnerability findings) pre-date that update and have **not** been re-measured here; zip was moved to the 9.x major the note below
>   called out (whether any advisory remains was not re-checked). The npm and Cargo audits must be re-run before any release claim.
>   Dependabot now watches cargo and npm as well as GitHub Actions.
> - Public inputs: the catalog now holds 48 sources (the 44 counted below were the 2026-11-25 numbers).
> - Validation: the Rust format, clippy (warnings as errors), full Rust test and front end gates now run together as
>   `make ci` on the build server (`Makefile`, AGENTS.md); the coverage thresholds and the cross-platform and release-binary
>   checks listed as outstanding were not re-measured in this note.
> - Policy tests: `src-tauri/tests/repo_policy.rs` forbids Python and unlisted shell scripts and requires every tracked
>   source file to have a row in `docs/ARCHITECTURE.md`.
> - Private material: `keys/` is git-ignored; console keys are located by `core/keyfile.rs` and never printed or committed.
> - Scope: the project has grown a game manager (offline install, move, removal, library, queue, MCP server and desktop
>   screens); none of that was part of this review.


## Publication status

The user cancelled GitHub publication and requested a private USB development
transfer instead. No commits or files were pushed. The reviewed working changes
remain uncommitted. This is a resumable development snapshot, not a release.

## Findings and prepared changes

- Public `main` was at `0092c9c`; it did not contain the local audit remediation
  (77 modified/deleted tracked paths and 36 new files at the initial inventory).
- `configs/config.json` and `configs/sources.json` contain relative paths, public
  repository references and app settings, with no apparent credentials in the
  reviewed versions. Removed their ignore rules in the prepared tree.
- Added `sources.defaults.json` for restore/starter behavior (44 sources). Existing
  `switch_configs.json`, `hosts_config.json`, `web_config.json`, icons and frontend
  assets were already tracked. The local MIT `LICENSE` was missing from Git.
- The old public packaging required ignored custom content and its Windows CI ZIP
  contained only the executable. The newer local assembler instead erased all
  catalogs/schemas into empty defaults. Prepared packaging now reads six explicit
  reviewed JSON inputs, creates fresh runtime state, and never copies custom data.
- Added eight offline packaging tests, public-config validation, publish allowlist
  entries, CI checks, exact-target binary selection and portable line-ending rules.
- Fixed Windows CRLF handling in the metadata checker and the Vitest hoisted-mock
  export. Added the missing `ssh_tests.rs` referenced by the local SSH module.
- Private `build/Custom_stuff` actually contains console keys, credentials and
  tokens. Its ignore rule must remain; those files are not public build inputs.
- Installation manifests/caches, `.env`, personal overrides, references and scratch
  tools are not required public source. They remain in the private USB snapshot
  where useful, except generated caches/build output.

## Validation and unresolved gates

- Clean `npm ci` completed in the isolated checkout.
- Public configuration validator: six files, 44 active and 44 default sources.
- Packaging regressions: 8 passed, 0 failed.
- Frontend behavior tests: 19 passed, 0 failed after fixing the helper.
- Frontend production build and stylesheet contract passed.
- Version metadata check passed after the CRLF correction; Rust formatting passed.
- Coverage gate FAILED: lines 58.73%, statements 56.74%, functions 68.33%,
  branches 44.55%; configured thresholds were intentionally not lowered.
- Fresh npm production audit: zero vulnerabilities.
- Fresh Cargo audit: 29 vulnerability findings and 25 allowed warnings; this
  supersedes the September notes. No dependency upgrades or audit suppressions
  were performed. Some remediation (notably zip) requires a major-version review.
- Rust compilation was interrupted when work changed to USB-only transfer;
  strict Clippy, Rust tests, release-binary smoke, cross-platform and manual GUI
  validation are outstanding. Newly added SSH tests have not been executed.
- Workflow changes and packaging logic have offline checks, not a live CI result.

## Continue on another computer

1. Extract the ZIP completely to a writable local disk, not directly inside the ZIP.
2. Read the transfer README, this audit, project `MEMORY.md`, `README.md` and `build.md`.
3. Install Node/npm, the pinned Rust toolchain and Tauri platform prerequisites.
4. Run `npm ci`, `npm run lint`, `npm run test:frontend:coverage`, and
   `node --test scripts/tests/*.test.mjs`.
5. Complete Rust format/check/Clippy/tests, address coverage and dependency findings,
   then verify a fresh portable build. Do not claim release readiness before that.
6. Recheck every proposed Git commit for private data. The transfer is deliberately
   broader than the public source allowlist. GitHub publication remains cancelled.

## Resources checked

- Live repository refs and GitHub repository API (public visibility).
- Installed Node v26.8.1 and Rust/Cargo 1.98.1; lockfile install succeeded.
- [Vitest mocking API](https://vitest.dev/api/vi): hoisted mocks must be available
  before mocked imports; the helper exports an alias rather than its hoisted declaration.
- Live RustSec database through `cargo audit`; re-run before choosing updated pins.
