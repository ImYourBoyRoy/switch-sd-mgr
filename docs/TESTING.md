# Testing and hardware labs

This guide describes the validation layers and the boundary between generated
fixtures and real cards. Do not use the main card (`SWITCH SD`) for writes.

## Build host

Use Remote_Build for Rust builds and project checks; the laptop is kept free of
large compiler builds. From the Remote_Build checkout:

```bash
python -m remote_build upload switch_sd_mgr <project-folder>
python -m remote_build rb task run switch_sd_mgr generic-make --param target=ci --param jobs=3 --wait
```

`make ci` runs Rust formatting, Clippy, Rust tests, frontend typecheck/lint,
style checks and frontend tests. `make ci-build` builds the CLI without running
tests. `make portable-linux` runs the Linux portable build, package and startup
verification; it does not run test suites. For this repository the project slug
is `switch_sd_mgr`; its exact disposable Cargo target is
`/dev/shm/cargo-target/switch_sd_mgr`, separate from durable source and
artifacts. The release workflow is the source
for published multi-platform artifacts. Cache maintenance must name the exact
project target through Remote_Build's guarded cache command; never purge shared
Cargo/sccache state, app/library data, or existing packages.

## Validation layers

1. **Source checks:** Rust formatting, Clippy and compile checks; frontend
   typecheck, lint and style rules.
2. **Automated tests:** Rust unit/repository-policy tests and frontend tests,
   run through the project CI target when requested.
3. **Generated-card scenarios:** `lab-run` with `--dir` uses a marked fake
   card and in-process fake sources. It uses no network or hardware.
4. **Real-card lab:** selected explicitly by `card:LABEL`, the `--real` flag
   and `--yes`. It writes a test card through the same journaled care writer;
   the main card is refused. Follow `.claude/skills/card-lab/SKILL.md` and
   record the plan, apply, verification, undo and console check separately.

The owner runs any required one-time elevated setup. Never type, inspect or
store a system password. Keys remain private and must not be printed or copied
into reports.

## Lab commands

- `lab-files-capture --card card:LABEL --out FILE` makes a deterministic
  manifest. It leaves `Nintendo/` out by default and lists key files without
  reading or hashing them. The output must not already exist.
- `lab-files-diff BEFORE AFTER` compares two manifests and returns a nonzero
  result when the cards differ.
- `lab-fake-card --out FOLDER` makes a marked, empty-folder-only fixture.
- `lab-fixture-older`, `lab-fixture-modified` and `lab-fixture-clean` create
  or remove only changes recorded in the lab journal. On a real test card,
  each write needs `--yes`.
- `lab-run SCENARIO --dir FOLDER` runs a generated-card scenario.
  `lab-run SCENARIO --target card:LABEL --real --yes --item ID` runs an
  approved scenario against a real test card, prints the planned actions, and
  saves a report outside the repository. `all` runs the real-card-compatible
  scenarios in sequence.

Real-card scenarios are writes even when the scenario name mentions a
refusal. Read the printed plan before authorizing the command. Do not use a
device letter or raw block path. If a run fails, keep its report and journal;
run the journaled cleanup only after reviewing what remains on the card.

## Evidence and limits

Keep generated reports, manifests and card data outside Git. Record the card
label, filesystem, operations, before/after verification and cleanup result,
but do not record keys or unrelated personal files. A successful generated
scenario proves behavior against its fixture, not console compatibility. A
successful Linux build does not prove Windows/macOS behavior or a real-card
write.

## The test pyramid, and how to run each layer

| Layer | What it proves | Run it | Where |
| --- | --- | --- | --- |
| Unit tests | One module, with fakes and temporary folders (`#[cfg(test)]` beside the code) | `make ci-test` (`cargo test`), or `cargo test <name>` | build server |
| Fake-card scenarios | "Make this card current" end to end: plan, build, apply, verify, undo, the refusal of a changed file, themes, a stop at every step | `make ci-labs`, or `switch-sd-mgr lab-run all --dir FOLDER --fake-sources`; the same scenarios run in-process as unit tests in `core/labrun.rs` | build server, CI, laptop |
| Command-line contract | Exit codes, the three-part error, the lab commands and the MCP server over standard input and output, on the real binary (`tests/cli_contract.rs`) | `make ci-test` | build server |
| Parity and help | Every MCP tool has its `games` command and its app command; every help text and README row names only what exists (tests in `main.rs` and `core/mcp.rs`) | `make ci-test` | build server |
| Policy | No Python, scripts only for building, the architecture index, one main-card guard, the care and lab writers, secrets and private data (`tests/repo_policy.rs`) | `make ci-test` | build server |
| Front end | Typecheck, lint, styles, component tests | `make ci-frontend` | build server |
| Real-card lab | What only hardware can prove: a real FAT card, the real sources, then the owner's check on the console | `make lab-real LABEL=... ITEM=...` | laptop, with the card |

`make ci` runs fmt, clippy (warnings are errors), all Rust tests, the fake-card scenarios and the front end, in that order. Every
layer except the last needs no card, no network and no keys, so it runs the same everywhere and by itself: there are no hand-made steps.

### Laptop rules

The laptop has 16 GB of memory. Rust builds and tests run on the build server, one agent at a time. Locally run only the front end
tests (`npx vitest run`, light), the final single `cargo build` when a binary is needed, and the real-card lab, which needs the card.
The server upload sends the files git lists (tracked, and new files that are not ignored), never `.git`, keys or `.env`; the policy
tests therefore read the uploaded set when there is no `.git`.

## The fake-card scenarios

`lab-run` runs a whole lab as numbered steps, each PASS or FAIL in plain words on standard error, and saves a JSON report (the lab
reports folder under the per-user data folder, or `--report FILE`; a report is never overwritten and is never part of the repository).
Exit code 0: every step passed. 1: a step failed or the run could not start. 2: wrong arguments. Every scenario starts by taking a
baseline manifest of the card and ends by putting back what the lab made and checking the card equals the baseline, also after a
failed step.

| Scenario | What it asserts |
| --- | --- |
| `care-install` | Plan says install; build and plan change nothing on the card; apply writes exactly the planned files; verify; the file manifest differs by exactly those files; undo returns the baseline |
| `care-replace` | The fixture places an older build (a few bytes changed, a record that says an older version); the plan says update, from that version; apply replaces exactly the planned files; undo returns the older state exactly |
| `care-refuse-changed` | A program file changed by one byte after its install is kept (`different_build`), and planning changes nothing |
| `care-nothing-to-do` | After an install the next plan says "Nothing to change" |
| `care-themes` | The Home Menu theme is moved to `contents_quarantine` intact (nothing deleted), and the undo moves it back (generated card only) |
| `care-firmware` | The fake source serves a small, valid system update (every file named by the start of its own SHA-256). The plan says place system software in `firmware/` (themes switched off first); build and plan change nothing on the card; apply writes exactly the planned `.nca` files, the record and the theme move; verify; a second plan says "already placed" and changes nothing; one placed file changed by a byte makes the undo refuse (the card moved on); undoing the change and then the apply returns the baseline. On a real card it runs only when named (it downloads the real release): `lab-run care-firmware --target card:SWITCHTEST --real --yes` |
| `care-interrupt` | The apply is stopped at every boundary; it then resumes to the same card as an uninterrupted run, or rolls back to the exact baseline (generated card only) |

```bash
# All of them, on generated cards in a folder you choose (nothing needs a network or a card):
switch-sd-mgr lab-run all --dir /tmp/lab-cards --fake-sources
# One of them, with the report where you want it:
switch-sd-mgr lab-run care-replace --dir /tmp/lab-card --report /tmp/lab-report.json
# The pieces on their own: a generated card, a manifest, a fixture, a diff, the clean-up
switch-sd-mgr lab-fake-card --out /tmp/card
switch-sd-mgr lab-files-capture --dir /tmp/card --out /tmp/before.json
switch-sd-mgr lab-fixture-older --dir /tmp/card --item labpad
switch-sd-mgr lab-files-capture --dir /tmp/card --out /tmp/after.json
switch-sd-mgr lab-files-diff /tmp/before.json /tmp/after.json   # exit 1: they differ
switch-sd-mgr lab-fixture-clean --dir /tmp/card                  # puts it back, checks the baseline
```

The generated card is a Switch-card-shaped folder (Atmosphere, Hekate, a Home Menu theme, the person's own settings, console data)
with a marker file. The fake world (`core/labfake.rs`) offers Atmosphere 1.12.2, Hekate 6.5.5 and one fake app, `labpad`, from an
in-process source. Fixtures and scenarios refuse a folder without the marker, and the main card's folder is refused by the one
guard (`core/guard.rs`). Plans, staged files and run records of a generated card live in a work folder beside it
(`<folder>.lab-work`) for the fixtures, or in a temporary folder for `lab-run`.

## Running a real lab safely

1. The test card is plugged in and mounted, and is named by label (`card:SWITCHTEST`); never `SWITCH SD`, never a device letter.
2. Pick an app the card does not have yet (`care-plan` shows what is not installed). Its id is the `--item`.
3. `make lab-real LABEL=SWITCHTEST ITEM=<id>` prints exactly what will be written and stops. Read it.
4. Run it again with `YES=1`. It runs `care-install`, `care-replace`, `care-refuse-changed` and `care-nothing-to-do` with the real
   online sources (`SCENARIO=care-install` runs one). Every write is a journaled care run with the old files saved first, and each
   scenario ends by undoing what it made and comparing the card with its baseline manifest.
5. If a step fails, the run still puts the card back and says whether the card equals the baseline. If it could not, the lab journal
   is kept: review it, then `switch-sd-mgr lab-fixture-clean --card card:LABEL --yes`.
6. The owner then checks the console (this step is hardware and stays manual) and the result is recorded in `docs/FORMATS.md` and `Todos.md`.

**The system software lab (`care-firmware`) is separate and is not part of `all`**, because it downloads the real release (about 340 MB from
`THZoria/NX_Firmware`, checked with the four checks of `firmware_fetch`) and writes about the same to the card's `firmware/` folder.
It needs no `--item`. Print what it would do, then run it:

```bash
cd src-tauri && cargo run --bin switch-sd-mgr -- lab-run care-firmware --target card:SWITCHTEST --real          # prints the plan, writes nothing
cd src-tauri && cargo run --bin switch-sd-mgr -- lab-run care-firmware --target card:SWITCHTEST --real --yes    # runs it
# the same through make (ITEM is required by the target but the scenario ignores it):
make lab-real LABEL=SWITCHTEST ITEM=system_software SCENARIO=care-firmware YES=1
```

It plans the system software, builds it, applies it, verifies every file's hash, checks that a second plan says it is already there, changes one
placed file by a byte to prove the undo refuses, puts that back, undoes the apply and compares the card with the baseline. Check that the card
has about 400 MB free first, and that nothing you want is in its `firmware/` folder: older `.nca` files there are saved first and put back by the
undo, other files are never touched. Nothing on the console changes in this lab; installing with Daybreak is a separate, manual step.

What the first two hand-made labs did by hand is now a command each:

| Hand step | Command |
| --- | --- |
| `find \| sha256sum` before and after, then `diff` | `lab-files-capture`, `lab-files-diff` |
| `cp`, `dd` and a `jq` edit of `installed.json` to fake an older build | `lab-fixture-older` |
| Appending a byte to a file by hand | `lab-fixture-modified` |
| `rm` of the fixture files, then comparing with the first capture | `lab-fixture-clean` |
| The whole recipe, typed command by command | `lab-run SCENARIO` |
| A one-shot script that sent `initialize` and `tools/call` to the MCP server | `switch-sd-mgr games <tool>` (the same JSON and checks), and the stdio contract test in `tests/cli_contract.rs` |

## Secrets and private data

`tests/repo_policy.rs` reads every file the repository holds (tracked, plus new files not ignored) and fails, naming the file and line
but never printing the text, on: private key blocks; GitHub, AWS, Google, Slack and OpenAI-style tokens; a long hex value assigned to
something called a key (only the documented dummy `master_key_00 = 00112233445566778899aabbccddeeff`, repeated, and a few published
AES test vectors are allowed); `password`, `secret` or `token` assigned a literal; email addresses (the example domains are fine);
IPv4 addresses (loopback and the documentation ranges are fine); a path in a named person's home folder (`/home/NAME`,
`/Users/NAME`, `/run/media/NAME`; placeholders such as `me`, `kid` and `u` are fine); and the owner's account and machine names, which
the test knows by hash, plus this machine's own account name. The project's public GitHub handle and the author's name belong in the
licence, the readme, the manifest, the updater's repository name and the pages that link to the public repository, and nowhere else.
Make a finding neutral: a placeholder name, a temporary folder, an environment variable or the dummy key. `.env`, `keys/`, `scratch/`
and `*.keys` are git-ignored and must never be tracked (a second test checks both). Keys are never put in a test, a report or a
fixture. The history was checked on 2026-11-29: no key file or token was ever committed (the only hex-key hits are the dummy key in
tests); history is not rewritten.

## Adding a scenario or a fixture

A scenario is a function in `core/labrun.rs` over the `LabEngine` interface (`core/labengine.rs`), so it runs on the fake engine and
on a real card alike; add it to `SCENARIOS`, add the row to the table above and to the `lab-run` help in `main.rs`. Anything that
changes a card goes through `api::lab_apply` and `api::lab_undo` (the one gate); `every_lab_writer_goes_through_the_guard` fails if a
lab module opens the gate or writes a file itself.
