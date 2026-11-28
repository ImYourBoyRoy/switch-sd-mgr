# Agent guide: Switch SD Manager

Tauri 2 + React 19 + Rust. Read `docs/PRODUCT_DESIGN.md` (the contract), `docs/ARCHITECTURE.md` (where everything is) and
`docs/API_SURFACE.md` (the exact commands) before changing behaviour.

## The contract in one line

Kid friendly, mother approved: plain words, one obvious next step, say before and show after, safe by default, errors in
three parts (what happened, what is still safe, what to do), never a password, nothing surprising.

## Rules that apply to every change

- **Rust only** at runtime and for shipped tooling. No Python, no new shell scripts (`src-tauri/tests/repo_policy.rs`
  enforces it; the old `tools/card` scripts are scheduled for removal).
- **One engine, three faces.** Behaviour lives in `src-tauri/src/core`, behind `core::api`. The GUI (`commands/`), the CLI
  (`main.rs`) and the MCP server (`core/mcp.rs`) are thin adapters with the same JSON. A feature exists in all three.
- **Plan, build, apply, finish, verify.** The plan is read-only. Only the apply step writes a card, through the platform
  elevation, with identity and old-bytes checks and an undo file. Memory-card-side work runs in a finish step after the
  console-side delta is applied.
- **Identify content by what it is**, never by file name: base, update, DLC, title id and version come from the content meta.
- **Byte exact or refuse.** Hash-check content before committing it; refuse what cannot be proven.
- **Every user-facing string** goes through `src/locales/en.json` (`t()`); every engine error maps to the three-part message.
- **Keep the docs current.** `docs/*.md` describe the code; every tracked source file must have a row in
  `docs/ARCHITECTURE.md` (a policy test checks it). Formats learned from hardware go in `docs/FORMATS.md`.

## Safety (hard rules)

- Never write to, mount for writing or run the CLI's writing commands against the main card (label `SWITCH SD`). The code
  refuses it too. Test cards are addressed by label (`card:SWITCHTEST`), never by device letter.
- `keys/prod.keys` and any console keys are private: git-ignored, never printed, logged, committed or sent anywhere except
  as a temporary owner-only file on the user's own build server for one run, deleted afterwards.
- Never type, store or read a system password. Card writes use the passwordless helper the user installed, or the OS
  elevation prompt. Ask the user to run one-time `sudo` setup commands themselves.
- Do not commit, push, tag or release unless the user says so. Pushing a branch is not a release.

## Building and testing

The laptop is small (16 GB). Build and test on the remote build server and keep the laptop free:

```bash
python -m remote_build upload <slug> <repo>          # from the Remote_Build toolkit
python -m remote_build rb task run <slug> generic-make --param target=ci --param jobs=3 --wait
```

`make ci` runs format, clippy with warnings as errors, all Rust tests, and the front end (typecheck, lint, styles, tests).
Other targets: `ci-build` (CLI only), `ci-frontend`, `ci-clippy`, `ci-test`. Run one agent at a time; parallel Rust builds
exhaust the laptop's RAM. Keep toolchains and dependencies at their latest stable versions (see `docs/UPDATE_AUDIT.md`).

## Hardware labs

Console behaviour is proven on a test card, not assumed. Follow `.claude/skills/card-lab/SKILL.md`: capture, plan, apply with
an undo file, verify, then the user checks on the console. Record what a lab proves in `docs/FORMATS.md` and `Todos.md`.
