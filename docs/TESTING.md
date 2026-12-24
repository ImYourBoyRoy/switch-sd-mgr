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
| Layout moves | `core/carecurrent.rs` tests on temporary cards (no network): an app kept loose in the old layout moves into its package folder (plan, build, apply, verify, undo: the new file is put first, the old program removed after it, saves and settings untouched, the old file back byte for byte after undo, the second plan says nothing to do), a same-named file that is not the app is never removed, a file changed between plan and build refuses the build; `core/carecontent.rs` tests the proof rules (name, place, record checksum, shared record); `src/views/care/moves.test.tsx` the review. The `lab-run` fake world has one app with one layout, so there is no layout-move scenario there. | `make ci-test`, `make ci-frontend` | build server |
| Command-line contract | Exit codes, the three-part error, the lab commands and the MCP server over standard input and output, on the real binary (`tests/cli_contract.rs`) | `make ci-test` | build server |
| Parity and help | Every MCP tool has its `games` command and its app command; every help text and README row names only what exists (tests in `main.rs` and `core/mcp.rs`) | `make ci-test` | build server |
| Helper protocol | The staleness rule of the passwordless helper (`platform/helperproto.rs`, `platform/helper.rs`): current, older, too new, missing entry point, cannot say; a rebuild alone never changes it; a fake installed script is really run and asked; the refusal is three parts (`core/cardapply.rs`, `core/api.rs`); `helper-protocol` and `helper-status` JSON (`tests/cli_contract.rs`). The real installed helper is only exercised by the owner (`helper-status` before a real-card lab) | `make ci-test` | build server |
| Names database | `core/namesdb.rs` tests: the defaults (keep up to date on, pictures off), the automatic look (a day, an hour after a failure, the switch), one conditional request, a damaged or much smaller list never replacing a good one, pictures only with the switch on, once, from the image host's hash; `core/titlenames.rs` (the plain entry of a title wins, only the image host's pictures are kept, version 1 caches); `core/titleinfo.rs` (what a Control said kept per console, never read for another); `core/api.rs` (the card's own name and picture win, a key gap names its part and says Lockpick, the emuMMC's own storage split); the real list is fetched by hand with `games names-db-update` (about 26 MB) | `make ci-test` | build server |
| Storage | `core/appstorage.rs` tests on temporary folders only: the defaults (automatic run on, 30 days, newest 5), settings refused out of range, downloads by age and the recent and in-use kept, staged plans kept for a pending plan or an unfinished run, the newest saved copy of every card always kept, an undo file an unfinished finish-journal entry needs kept (a damaged journal refuses), saved runs by card, caches only by their listed paths, backups never removed, the plan hash, links and paths outside the folders never touched, the once-a-day run touching only downloads and stage; `src/views/StoragePanel.test.tsx` (the panel against the mock engine) | `make ci-test`, `make ci-frontend` | build server |
| Policy | No Python, scripts only for building, the architecture index, one main-card guard, the care and lab writers, secrets and private data (`tests/repo_policy.rs`) | `make ci-test` | build server |
| Front end | Typecheck, lint, styles, component tests | `make ci-frontend` | build server |
| Real-card lab | What only hardware can prove: a real FAT card, the real sources, then the owner's check on the console | `make lab-real LABEL=... ITEM=...` | laptop, with the card |

`make ci` runs fmt, clippy (all targets, `-W clippy::pedantic -D warnings`, the same command as the GitHub workflow; the crate opts out of pedantic in `lib.rs`, `main.rs` and the two integration tests that predate it), all Rust tests, the fake-card scenarios and the front end, in that order. Every
layer except the last needs no card, no network and no keys, so it runs the same everywhere and by itself: there are no hand-made steps.

### Laptop rules

The laptop has 16 GB of memory. Rust builds and tests run on the build server, one agent at a time. Locally run only the front end
tests (`npx vitest run`, light), the final single `cargo build` when a binary is needed, and the real-card lab, which needs the card.
The server upload sends the files git lists (tracked, and new files that are not ignored), never `.git`, keys or `.env`; the policy
tests therefore read the uploaded set when there is no `.git`.

## Reading a real card without writing (SWITCH2, the owner's card)

Read-only commands against `card:SWITCH2` need the local debug build of the CLI (one `cargo build` is allowed; the card is never mounted for writing and no `sudo` is run): `games installed-titles --image card:SWITCH2` (the 18 games, each with its card-read name and picture, `meta[id].name_source` `control`, `icon_source` `card`; the second look is cached per console), `games emummc-games --image card:SWITCH2` (the emuMMC's own 7 titles), `games care-cards` (`facts.console_fingerprint` is different for every console) and `games names-db-status` / `names-db-update` (the real public list). Nothing is written to the card; the only files written are the app's own cache and settings.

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
| `care-set-up` | A generated blank card (the lab marker and the operating system's own folder only): the plan installs Atmosphere and Hekate and nothing else; build and plan change nothing on the card; apply writes exactly the planned files; verify; the next plan has nothing left to add for the start-up files; the undo returns the blank baseline (generated card only) |
| `care-tidy` | A generated card with sys-patch, the old signature patches (`es_patches`, `nfim_ctest`, `fs_patches`) next to the person's own `bluetooth_patches`, and an emuMMC kept as files whose Nintendo folder holds empty hash folders next to one that holds a game file. An unknown tidy-up is refused in three parts; the plan lists exactly the signature files and the emptied folders (never the own patch, never `exefs_patches`, never the folder with the game file); build and plan change nothing on the card; apply removes exactly the planned files and folders; verify; the own patch, `exefs_patches` and the game folder stay; the next tidy plan has nothing left (`tidy_nothing`); the undo returns the baseline with every folder made again (generated card only) |
| `care-themes` | The Home Menu theme is moved to `contents_quarantine` intact (nothing deleted), and the undo moves it back (generated card only) |
| `boot-menu` | The boot menu on a generated card: read in plain words; an emuMMC entry refused on a card with no emuMMC (nothing written); a SysNAND entry added as the default; the original firmware entry added with its fuse warning and refused as the default; a move that keeps the default on its entry; a rename; a removal; the waiting time; each change applied through the one gate and read back byte for byte with only `bootloader/hekate_ipl.ini` differing; a stale plan refused; the undo of an older change refused while later ones are on the card; the undo of every change in reverse order returning the baseline (generated card only; the real-card boot menu lab is by hand with `games boot-menu-*`, see `docs/DESIGN_SD_CARE.md` section 32) |
| `care-firmware` | The fake source serves a small, valid system update (every file named by the start of its own SHA-256). The plan says place firmware in `firmware/` (themes switched off first); build and plan change nothing on the card; apply writes exactly the planned `.nca` files, the record and the theme move; verify; a second plan says "already placed" and changes nothing; one placed file changed by a byte makes the undo refuse (the card moved on); undoing the change and then the apply returns the baseline. On a real card it runs only when named (it downloads the real release): `lab-run care-firmware --target card:SWITCHTEST --real --yes` |
| `care-firmware-force` | The generated card's `firmware/` folder already holds an older update, a note and a file in a sub-folder. A plan without approval leaves the firmware out as `firmware_folder_not_empty` (three parts) and writes nothing; with approval every file is saved first and removed, the new set is placed, the card shows exactly the planned changes, and the undo puts every old file back (the card equals the baseline). Generated card only |
| `care-interrupt` | The apply is stopped at every boundary; it then resumes to the same card as an uninterrupted run, or rolls back to the exact baseline (generated card only) |
| `emummc-files` | A generated file-based emuMMC (`core/labemummc.rs`): a valid 89 MiB NAND (GPT, BIS-encrypted FAT32 SYSTEM and USER) as BOOT0, BOOT1 and 23 parts of 4 MiB with a Hekate-style `emummc.ini` and `file_based` marker. Discovery; the partition table, the files of both encrypted file systems, `nand-info` and `nand-diff` read through the files exactly as from the one image; a gap, a short middle part and a missing BOOT1 refused with their reasons; a delta built on an overlay over the files (boot-region writes and new files in SYSTEM and USER that cross part boundaries); the card gates refuse and a dry run writes nothing; the apply through the file writer leaves exactly the bytes written directly to the NAND with no file grown; the read-back; the undo gives back the SHA-256 of every file; a restore from a backup image onto a copy and its undo; a part file refused as a plain image. Makes and removes its own files in the folder given (about 400 MB at its peak): `lab-run emummc-files --dir FOLDER` |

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

**The firmware lab (`care-firmware`) is separate and is not part of `all`**, because it downloads the real release (about 340 MB from
`THZoria/NX_Firmware`, checked with the four checks of `firmware_fetch`) and writes about the same to the card's `firmware/` folder.
It needs no `--item`. Print what it would do, then run it:

```bash
cd src-tauri && cargo run --bin switch-sd-mgr -- lab-run care-firmware --target card:SWITCHTEST --real          # prints the plan, writes nothing
cd src-tauri && cargo run --bin switch-sd-mgr -- lab-run care-firmware --target card:SWITCHTEST --real --yes    # runs it
# the same through make (ITEM is required by the target but the scenario ignores it):
make lab-real LABEL=SWITCHTEST ITEM=system_software SCENARIO=care-firmware YES=1
```

It plans the firmware, builds it, applies it, verifies every file's hash, checks that a second plan says it is already there, changes one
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


## The emuMMC firmware lab (owner, with a COPY of an image first)

`emummc_firmware` (`games emummc-firmware`) is not part of `make ci` and `lab-run`: it needs the console keys and a real emuMMC, neither of which the build server has. Nothing in CI builds an emuMMC image, so the delta route is proven only by what the owner runs here. Every step before the last one writes nothing to a card. **Never an original image or the main card.**

1. **Image copy first (no card).** Make a copy of the 21.2.0 base image under `~/switch-sd-backups/rehearsal/` (never write the originals, which are read-only):
   `cp --reflink=auto ~/switch-sd-backups/<base image> ~/switch-sd-backups/rehearsal/emummc-delta-lab.img`
   then, with the keys the program finds itself:
   `switch-sd-mgr games emummc-firmware --card ~/switch-sd-backups/rehearsal/emummc-delta-lab.img --plan-only`
   (it downloads and proves the newest system update on this computer and prints the plan line, the discovered boot packages, the counts and the warning; nothing is written). Then, with the version it printed as `target`:
   `switch-sd-mgr games emummc-firmware --card ~/switch-sd-backups/rehearsal/emummc-delta-lab.img --confirm 23.5.0`
   It builds the delta, applies it to the copy with an undo file under `~/switch-sd-backups/deltas/`, and reads the copy back (`verified.ok` must be true). Undo it and compare: `switch-sd-mgr delta-apply <undo_file> --test-image ~/switch-sd-backups/rehearsal/emummc-delta-lab.img --yes`, then `switch-sd-mgr device-hash` of the copy (hash it before the apply, after the apply and after the undo) must be identical before and after. The in-place install `firmware-install --apply --yes` on a second copy must give the same bytes in the changed ranges: `switch-sd-mgr delta-verify` of the delta against that copy must say it already holds the new bytes.
2. **The card.** `SWITCHTEST` only. `switch-sd-mgr helper-status` must say the passwordless helper is current (`helper_state: current`, decided by the helper protocol, never by the build); a helper installed before protocol numbers existed, or one that says "needs a one-time refresh", needs the one-time setup first: `sudo switch-sd-mgr helper-install` (never type or give the password to an agent). Then `switch-sd-mgr games emummc-firmware --card card:SWITCHTEST --plan-only`, read the plan, and `switch-sd-mgr games emummc-firmware --card card:SWITCHTEST --confirm <target>`. The apply refuses a card that changed since the plan and keeps an undo file; check `verified.ok`, eject, boot it through Hekate's emuMMC entry on the console, and launch a game. To put it back: `switch-sd-mgr delta-undo <undo_file> --card SWITCHTEST --yes`.
3. **Record** what was proven in `docs/FORMATS.md` and `Todos.md`.

## A file-based emuMMC (owner lab, on a card you choose; never the main card)

CI proves the layout, the split reader, the file writer and the undo on a generated emuMMC (the `emummc-files` scenario above), but nothing has written a real file-based card. Before trusting it on one: (1) make a full copy of the card's `emuMMC/<name>/eMMC` folder on this computer (about 30 GB; every part, BOOT0 and BOOT1) and run the read-only commands on the copy by its part file: `switch-sd-mgr nand-info --image <copy>/eMMC/00 --keys <keys of THAT console>` (a file-based emuMMC from another console needs that console's keys); (2) rehearse `emummc-restore --card <copy>/eMMC/00 --image <backup>` and `emummc-firmware --card <copy>/eMMC/00` on the copy, then `delta-apply <undo> --test-image <copy>/eMMC/00 --yes` and compare the SHA-256 of every part with the original copy; (3) only then, on a card whose emuMMC you can afford to lose, `switch-sd-mgr games emummc-firmware --card card:LABEL --plan-only`, read the plan, and run it with `--confirm`; no helper and no password are needed (the files are written through the normal mount), the card must be mounted. Record what you saw in `docs/FORMATS.md` and `Todos.md`.

## The emuMMC restore lab (`emummc_restore`: put an emuMMC back from a backup image)

`emummc_restore` (`games emummc-restore`) needs no keys (they only name the versions), so unlike `emummc_firmware` CI proves it end to end on generated files: the unit tests in `core/emmcrestore.rs` (the compare and merge of the differing pages at the edges: identical, one page, a trailing partial page, everything different, bridging, chunk size never changing the ranges; the streaming compare of two files with progress, cancel and a short side; the delta holding the image's bytes and the writer applying it and its undo file restoring the exact bytes; the read-back; the MBR window and the no-emuMMC refusal; the checksum file; the plan hash) and two integration tests in `tests/cli_contract.rs` (a generated backup and image copy through the real binary: plan writes nothing, no or wrong `confirm` refuses, the plan_hash writes, `verified.ok`, the second run is `nothing_to_do` with exit 0, then `delta-apply <undo_file> --test-image <copy> --yes` gives back the exact original bytes; and the refusals: main card label, size mismatch, checksum mismatch, backup onto itself, a change in the first 4 KiB of an image copy). Both run in `make ci`.

What CI cannot prove is the card: the MBR window of a real card, the writer's identity gates on it and the speed. The lab, one step at a time, never the main card, never an original backup (the write target of the first step is a COPY under `~/switch-sd-backups/rehearsal/`):

1. **A real-size copy first (no card).** With a copy of the backup in place (`cp --reflink=auto <backup> ~/switch-sd-backups/rehearsal/emummc-delta-lab.img`): `switch-sd-mgr games emummc-restore --card ~/switch-sd-backups/rehearsal/emummc-delta-lab.img --image <backup> --plan-only` (it reads both 31 GB files, a few minutes; the plan says how many areas differ and the `plan_hash`; a `.sha256` file next to the backup is checked), then the same with `--confirm <plan_hash>`. Hash the copy before and after with `switch-sd-mgr device-hash`: after the restore it must equal the backup's SHA-256, and after `switch-sd-mgr delta-apply <undo_file> --test-image <copy> --yes` it must equal what it was before the restore.
2. **The card.** `SWITCHTEST` only. `switch-sd-mgr helper-status` must say the passwordless helper is current. Unmount nothing by hand: the writer refuses a mounted emuMMC partition by itself (the FAT partition of the card may stay mounted). `switch-sd-mgr games emummc-restore --card card:SWITCHTEST --image <backup> --plan-only`, read the plan line (it names both firmware versions when the keys are found), then `switch-sd-mgr games emummc-restore --card card:SWITCHTEST --image <backup> --confirm <plan_hash>`. The result names the undo file; to put the card back as it was before the restore: `switch-sd-mgr delta-undo <undo_file> --card SWITCHTEST --yes`. Afterwards `switch-sd-mgr device-hash` of the card's partition equals the backup's SHA-256 (`image-verify <backup> --card SWITCHTEST` does the same comparison).
3. **Record** what was proven, and how long the compare took per GB, in `docs/DESIGN_SD_CARE.md` (section 30) and `Todos.md`.

## Plug in and go: what each layer proves (2026-12-02), and the owner's check on a real card

| Layer | What it proves | Where |
| --- | --- | --- |
| Unit tests with the card writer replaced | The emuMMC step runs AFTER the card's files, its record is saved BEFORE the writer starts, an Undo puts the emuMMC back BEFORE the files and never the files alone, an emuMMC that cannot be put back leaves the files alone in three parts, files that cannot be put back after the emuMMC was say the card still starts, runs say whether they included the firmware, a stop before the writer says `not_changed` | `core::api::tests` (`FakeEmummc`), `core::carecurrent::tests` (the emuMMC step is the last step; a missing key file is refused before any download, by name, and only left out inside "make this card current") |
| CLI contract | `games emummc-backups` lists the images of the home backups folder newest first, names the `.sha256` neighbours, guesses no fit without a card, writes nothing | `tests/cli_contract.rs` |
| Front end, mock engine | One review and one confirm for the files and the firmware (emuMMC last, the order warning); the stage strip (four stages, what can and cannot be stopped, the clock, never goes back); the result row and the Undo that puts both back; a partly finished update planned again (never repeated); the missing key file; the restore screen (the list, the calm states, compare, confirm by typing the card's name, four stages, result, Undo, refusal, stopped comparison, a card that already matches) | `src/views/care/combinedUpdate.test.tsx`, `src/views/restore/restore.test.tsx`, `src/api/format.test.ts`, `src/api/realApi.test.ts` |
| Fake-card scenarios (`make ci-labs`) | Unchanged: they force the folder route (`system_route: folder`), so the file placement is still proven. **No new scenario:** the emuMMC route needs a card with an emuMMC partition and the console keys, which no generated card has | `core/labrun.rs` |

**Owner lab: the combined confirm on `SWITCHTEST` (nothing in CI can run it).** Roll the card back first (`games emummc-restore --card card:SWITCHTEST --image <21.2.0 backup> --plan-only`, then the screen **Put my emuMMC back** or `--confirm <plan_hash>`), run `sudo switch-sd-mgr helper-install` yourself if `helper-status` says the helper needs a one-time refresh, make sure `keys/prod.keys` is in the app's workspace (Settings shows it), then on My SD press **Update all** and read the one review: the steps must end with the firmware, the sentence must say "offline, inside this card's emuMMC". Confirm once. Afterwards: My SD must say the card was updated including the firmware, `games care-runs --card card:SWITCHTEST` must show `system_software: "applied"` and the target version, and `games nand-info --image card:SWITCHTEST` must read the version. Then press **Undo** in the result (or the bar): the emuMMC goes back first (the version reads 21.2.0 again), then the files. Boot it through Hekate only after the version is the one you want. Never the main card.

**Recorded (2026-12-18, SWITCHTEST, the command line against the real card):** the same combined run was done as `care-plan --refresh`, `care-build --confirm <hash>`, `care-apply --confirm <hash>` and `care-undo --confirm <run id>` with a release build of the CLI (`make cli-release` on the build server, then copied to the laptop, because the card is on the laptop): apply 35 s, undo 22 s, the emuMMC read 23.6.0 after the apply and 23.5.0 after the undo, 15 of 15 saved files identical afterwards. The screen's one confirm and the console boot are still the owner's check.

## Capabilities, SysNAND games and honest health (2026-12-02)

* **Where a card's games live** (`core/cardgames.rs`): unit tests build the layouts on a temporary folder (no emuMMC, an emuMMC with and without its own Nintendo folder, a card with nothing) and the real SWITCH2 shape (`nandstore::tests::real_card_layout`: sparse parts of the real sizes, part `00` with zeros then the GPT). No key and no hardware needed.
* **The SysNAND reader** (`core/sysnand.rs`): the survey (counting files and bytes without a key), the seed problems in words, and the inventory built from content lists (sizes from the real files, updates and extras under their game, a missing part found). Opening real NAX0 files needs a console's keys, so that part is proven read-only on the owner's own card by hand (`games installed-titles --image card:SWITCH2`, `games card-health --image card:SWITCH2`): 394 of 394 headers opened. Do not put those keys in a test.
* **Keys**: `keyfile` tests use fake key files (card file before workspace, never another card's, an unreadable card file skipped, the fingerprint stable per console and never the key).
* **Health**: `cardhealth` tests (a healthy card lists its passed checks and what it did not read) and `healthfiles` tests (a missing part is a problem, an unopenable list and a missing seed are never a problem).
* **The games check** (`core/gamescheck.rs`, `games check`): unit tests build a scratch memory card with the real writer (`SdTarget::write_nca_reader`, so the files are genuine NAX0 split folders) and a FAT volume for the console storage, with one good game over several 1 MiB reads, one with a flipped byte in a file (`damaged`, `does_not_match`), one whose file is missing (`incomplete`), one whose header was changed (`unreadable`, never "damaged"), an archived game (skipped), a game recorded on another card (`not_checked`) and a good game on the console storage. They assert each status and problem, the totals and the headline, that progress is in bytes with a true total and ends at `done == total`, that a stop returns `Cancelled` in three parts, that `only` limits the check and names a game that is not there, that a card that cannot be opened leaves its games `not_checked` (never good, never a problem), a cut-off copy is `wrong_size`, and that the card's folder is byte for byte the same afterwards (a digest of every path and byte before and after). `gamescli` tests cover `games check --game` and the exit code. Not proven by any test: reading a real card (speed, a real console's split chunks), which is for the owner's own card with `games check --image card:SWITCHTEST` (read-only).
* **Screens**: `src/views/games/sysnandCard.test.tsx` against the mock engine's SWITCH2-shaped card (`createMockApi({ switch2Card: true })`, in the browser `?mock=1&card=switch2`).
* **Read-only checks on a real card** (the owner's SWITCH2): run the CLI against `card:SWITCH2` only with commands that read (`games care-status`, `games installed-titles`, `games card-health`, `games clone-plan`, `nand-info`); never a writing command, and never a keys file printed.

## Backups: what each layer proves (2026-12-02), and the owner's lab

| Layer | What it proves | Where |
| --- | --- | --- |
| Unit tests, `core/emmcbackup.rs` | Every identity class (`match`, `different_card`, `different_console`, `unknown`) and every layout refusal (`missing`, `size_differs`, `type_differs`) from a record and a card; the plain sentence naming both consoles; the free-space rule with the 15 GiB reserve (and an unreadable free space starting nothing); the single-pass copy (header, window, hash, progress), a stop or an unreadable source deleting the unfinished file, an existing `.part` never overwritten; the record written whole and read back (damaged, newer format); names that never collide; the FAT, FAT16 and exFAT volume serial | `make ci-test` |
| Unit tests, `core/api/backups.rs` | Plan, confirm, backup, read-back and listing on generated image copies with fake keys (a key is never written to the record; another console's keys make the same image another console's); a full disk, a stop and a folder on a card start or leave nothing; verify (a flipped byte, a short file, the check mark returning); a record for an image that has none (a bad `.sha256` refuses, a second record refuses); every guard class through `emummc_restore` (the write refused without the name and the tick) | `make ci-test` |
| CLI contract, `tests/cli_contract.rs` | `games emummc-backup-plan`, `emummc-backup`, `emummc-backup-verify`, `emummc-backup-record`, `emummc-backups` and the guards of `emummc-restore` through the real binary: the plan writes nothing and carries no key, no confirmation makes nothing, the backup is byte exact and recorded (or, on a computer without 15 GiB to spare, refused in three parts), a flipped byte shows as damaged, a restore from another console needs `--confirm-name` and `--acknowledge-replace` and writes nothing without them | `make ci-test` |
| MCP parity | The four new tools exist on the three faces (`TAURI_PARITY`), write tools are absent without `--allow-write`, descriptions start with `WRITES` exactly when they write | `make ci-test` |
| Front end, mock engine | The top sentence in each state, the repository (pills, Verify, Add a record, Open folder), the backup's plan and its blocked state, two stages and Stop, every restore guard (quiet match, another console with the tick, no record, no emuMMC, another size), the "Back up first" notice, Saved copies | `make ci-frontend` |

**Owner lab: back up `SWITCHTEST`'s emuMMC and restore it (nothing in CI can run it).** Needs about 30 GB free on the computer plus the 15 GiB reserve, the helper current (`helper-status`), and the card plugged in. 1) Backups, press **Back up my emuMMC**, read the review (the folder, the free space, the time), confirm; it reads the card for about 20 to 40 minutes, then reads the file back (about 30 minutes in all on SWITCHTEST). Or on the command line: `switch-sd-mgr games emummc-backup-plan --card card:SWITCHTEST`, then `emummc-backup --card card:SWITCHTEST --confirm <plan_hash>`. 2) `switch-sd-mgr games emummc-backup-verify --image <the new .img>` must say `match`; the row must say Verified and This emuMMC. 3) Restore it onto the same card (Restore…, or `emummc-restore --card card:SWITCHTEST --image <the new .img> --plan-only`): the guard must say `match` and the plan `nothing_to_do` (the card already holds it). To see a write, change something in the emuMMC first (or restore an older backup), then restore the new one. 4) Try the guards without writing: `--plan-only` of the old image `emummc-sdc2-...BEFORE-firmware.img` (it has no record: `unknown`, needs the name and the tick). Never the main card; a backup of SWITCH2 is read-only and allowed, a restore onto it is not.

**Recorded (2026-12-02, SWITCHTEST, the card only read):** plan, backup (copy 1269 s, read-back 504 s), verify (`match`, 473 s) and a plan-only restore of the new image (934 s, `nothing_to_do`, guard `match`). A backup of a 29 GiB emuMMC therefore takes about 30 minutes in all over a card reader; the plan's first estimate (about 8 to 26 minutes) was shorter than that, so the estimate now assumes a card reader of 15 to 90 MB/s and a disk of 50 to 300 MB/s (about 8 to 46 minutes for this card).


## Engine calls (what the screens ask, and how to count it)

The screens read through one shared store (`docs/ARCHITECTURE.md`, "The data layer"), so walking between screens must not ask the engine again. Two ways to see it:

- `src/views/dataLayer.test.tsx` renders the whole app against the mock engine with its calls counted (`src/api/callCount.ts`) and pins the walk My SD, Homebrew, the four Games tabs and back (one care status, one games list, one library
  folder list, one update plan), that one game move forgets only the games, and that Look again reads once. The same walk with `cache={false}` on `GamesApiProvider` prints the numbers without the store.
- In the browser preview, `?mock=1&calls=1` leaves the counter on `window.__engineCalls` (`.calls` by method name, `.total()`, `.reset()`).

What is still read each time it is asked: the engine's own `care_status` (it reads the card's files, finds the apps and compares them; there is no card-revision cache on the engine side yet), `planUpdates` (a library look-through plus the plan)
and the card health report. The store keeps their answers; a miss is what costs.
