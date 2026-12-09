# Agent guide: Switch SD Manager

Tauri 2 + React 19 + Rust. Read `docs/PRODUCT_DESIGN.md` (the contract), `docs/ARCHITECTURE.md` (where everything is) and
`docs/API_SURFACE.md` (the exact commands) before changing behaviour.

## The contract in one line

Kid friendly, mother approved: plain words, one obvious next step, say before and show after, safe by default, errors in
three parts (what happened, what is still safe, what to do), never a password, nothing surprising.

## Rules that apply to every change

- **Rust only** at runtime and for shipped tooling. No Python anywhere, and shell, batch or PowerShell only under `scripts/`,
  `Build.bat` and `.github/` for building and packaging (`src-tauri/tests/repo_policy.rs` enforces it; `tools/` holds only a
  README that maps the former card tools to the Rust commands that replaced them).
- **Help tells the truth.** Every command has a one-line description and an example in `src-tauri/src/clihelp.rs`; tests fail
  on a command, flag or file named in any help text, MCP description or README table that does not exist. Add the row when you add
  a command.
- **One engine, three faces.** Behaviour lives in `src-tauri/src/core`, behind `core::api`. The GUI (`commands/`), the CLI
  (`main.rs`) and the MCP server (`core/mcp.rs`) are thin adapters with the same JSON. A feature exists in all three.
- **Plan, build, apply, finish, verify.** The plan is read-only. Only the apply step writes a card, through the platform
  elevation, with identity and old-bytes checks and an undo file. Memory-card-side work runs in a finish step after the
  console-side delta is applied.
- **Identify content by what it is**, never by file name: base, update, DLC, title id and version come from the content meta.
- **Byte exact or refuse.** Hash-check content before committing it; refuse what cannot be proven.
- **Every user-facing string** goes through `src/locales/en.json` (`t()`); every engine error maps to the three-part message.
- **Games the app cannot reach are never changed.** `core/cardgames.rs` decides where a card's games live (`emummc`, `sysnand`, `unknown`) and what the app may do; any command that moves, removes or updates a game starts with `Target::require_can_change` (the same three-part refusal on every face) and every screen reads `facts.games` (`cardGames` in the front end), never its own guess. A card is read with its own `switch/prod.keys` first (`keyfile::resolve_for_card`); a check that could not run is `unchecked` in Card health, never a problem.
- **Keep the docs current.** `docs/*.md` describe the code; every tracked source file must have a row in
  `docs/ARCHITECTURE.md` (a policy test checks it). Formats learned from hardware go in `docs/FORMATS.md`.

## Safety (hard rules)

- **The main card (label `SWITCH SD`) is written only with the owner's say-so.** The owner lifted the testing lock on 2026-12-03
  (`docs/DESIGN_SD_CARE.md` section 42): the app maintains that card like any other, with the same plan, identity check,
  old-bytes check, saved copies and undo file. Agents still do not write to it on their own: labs and tests use the test card
  (`card:SWITCHTEST`, addressed by label, never by device letter), and the owner applies changes to `SWITCH SD` from the app.
  The switch is one constant in `src-tauri/src/core/guard.rs`; putting it back is a deliberate edit and a test says so.
- `keys/prod.keys` and any console keys are private: git-ignored, never printed, logged, committed or sent anywhere except
  as a temporary owner-only file on the user's own build server for one run, deleted afterwards.
- Never type, store or read a system password. Card writes use the Rust writer (`delta-apply`), passwordless through the helper
  the user installed once with `sudo switch-sd-mgr helper-install` (see `helper-status`), or through the OS elevation prompt.
  Ask the user to run one-time `sudo` setup commands themselves; never run `sudo` or any elevated command yourself.
- Do not commit, push, tag or release unless the user says so. Pushing a branch is not a release.

## Building and testing

The laptop is small (16 GB). Build and test on the remote build server and keep the laptop free:

```bash
python -m remote_build upload switch_sd_mgr <repo>   # from the Remote_Build toolkit
python -m remote_build rb task run switch_sd_mgr generic-make --param target=ci --param jobs=3 --wait
```

`make ci` runs format, clippy with warnings as errors, all Rust tests, and the front end (typecheck, lint, styles, tests).
Other targets: `ci-build` (CLI only), `ci-frontend`, `ci-clippy`, `ci-test`, `ci-labs` (the fake-card lab scenarios). How to run every test layer, the
real-card labs and the secrets policy: `docs/TESTING.md`. Run one agent at a time; parallel Rust builds
exhaust the laptop's RAM. Keep toolchains and dependencies at their latest stable versions (see `docs/UPDATE_AUDIT.md`).

Reuse the remote project's warm build cache across ordinary changes; do not
request a cold build after each edit. The generic-make ci target verifies code
but does not collect portable release packages; package artifacts come from
the reviewed release workflow. A cold rebuild or cache purge is for a
toolchain/lockfile change, a confirmed cache fault, the configured
age/high-water policy, or release acceptance. Purge only the exact project
slug's target through Remote_Build's guarded cache policy. Never clear shared
Cargo/sccache state or use a broad full-clean command as routine maintenance.

For old local outputs, target/debug is compiler/test output and may be
recreated only after related processes have stopped and any needed artifacts
are verified elsewhere. Preserve /build, /build_portable, /scratch, keys,
portable packages, and user card/workspace data. Do not remove release bundles
or archives as part of target-cache cleanup.

## Version policy

Manifests state **minimum versions and put no artificial ceiling on them**: Cargo and npm use caret minimums (no cap inside a
major; the lockfiles hold the exact versions and are committed), the Rust toolchain floats on `stable` with `rust-version` as
the minimum, Node is `>=26` with CI on the latest LTS, and GitHub Actions use floating major tags (for example
`anchore/sbom-action@v0`). Next majors are taken on purpose through the update workflow (`docs/UPDATE_AUDIT.md`), because an
uncapped range would let a fresh install jump to a breaking major. The only holds are documented ecosystem blocks (today:
ESLint 9 and TypeScript 6 until the lint plugins support the next majors).

## Hardware labs

Console behaviour is proven on a test card, not assumed. Follow `.claude/skills/card-lab/SKILL.md` (use `lab-run`, `lab-files-capture` and the `lab-fixture-*` commands, never hand-typed
shell steps): capture, plan, apply with an undo file, verify, then the user checks on the console. Record what a lab proves in `docs/FORMATS.md` and `Todos.md`.
