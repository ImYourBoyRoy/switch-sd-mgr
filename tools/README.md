# tools/

This folder holds only this file. Every operational tool of the project is a command of the Rust program
(`switch-sd-mgr ...`), so it is versioned, tested, identical on Linux, Windows and macOS and needs no shell,
no Python and no external tool (`lsblk`, `dd`, `fsck`, `sfdisk`). Throwaway work goes in `scratch/`
(git-ignored, owner-only); a scratch script that proves useful is promoted into the binary as a command and
added to the README command table. The repository guard `src-tauri/tests/repo_policy.rs` fails on any Python,
on any shell, batch or PowerShell script outside `scripts/`, `Build.bat` and `.github/` (build and packaging
only), and on anything new under `tools/`.

`switch-sd-mgr` in the examples is the program file (`Switch_SD_Manager` in the portable package).

## Where the former card tools went

The first hardware labs used a set of shell and Python tools in `tools/card/`. They are removed; this is the
map from each one to what replaces it. Every safety gate they had (USB or removable disks only, never the
main card `SWITCH SD`, the card's identity and the old bytes checked before the first write, the undo file
written and verified first, read-back verification afterwards) lives in the Rust commands.

| Former tool | Replaced by | Notes |
| --- | --- | --- |
| `apply-delta.py`, `apply-delta.sh` | `delta-apply`, `delta-undo` (`core/deltaapply.rs`, `core/cardapply.rs`, `platform/`) | The same gates plus the partition-table gate; works on Linux, Windows and macOS; the app, the MCP server, the queue and `games delta-apply` use it too. |
| `hash-device.py` | `device-hash` (`--consistency N` for the direct-I/O re-read check on Linux) | Fails loudly on a short or empty read. |
| `copy-image-verified.sh` | `image-copy SOURCE COPY` (`core/imagetools.rs`) | Never overwrites, owner-only, keeps zero runs sparse, checks free space, proves the copy by hashing. |
| `verify-image-on-card.sh` | `image-verify IMAGE --card LABEL` (`core/imagetools.rs`) | Read-only byte-for-byte comparison with the card's emuMMC partition. |
| `install-sudo-helpers.sh` | `sudo switch-sd-mgr helper-install`, `helper-uninstall`, `helper-status`, `helper-protocol` (`platform/helper.rs`, `platform/helperproto.rs`) | One-time, Linux only. Installs a root-owned copy of the program and a validated sudo rule for exactly its `elevated-apply` entry point. Windows and macOS use the operating system's own prompt and need no setup. |
| `99-switch-sd-mgr-read.rules` | Installed by `helper-install` (skip with `--no-udev-rule`), removed by `helper-uninstall` | Read-only access to USB disks for one account, so reading a card needs no rights. |
| `lib/cards.sh` | `platform/` (`enumerate_disks`, `select_card_target`) and `core/cards.rs` | Label lookup, USB and main-card checks, mount table: now Rust, no `lsblk`. |
| `patch-card-boot-regions.sh` | Obsolete as a tool | BOOT0 and BOOT1 are ordinary ranges inside the emuMMC window of a delta, so `delta-apply` writes them like any other. The offline firmware install on the delta writer (planned, see `docs/PRODUCT_DESIGN.md`) will emit them in its delta. |
| `prepare-testsd.sh` | Obsolete for the product | Wiping, partitioning and formatting a card is hekate's "Partition SD card" (or the operating system's disk tool); the product never wipes a card. Building a card from an image is the planned "Clone to a new SD card" (see `docs/PRODUCT_DESIGN.md`), which will do it with the same gates and a typed confirmation. |
| `repair-sd-fat.sh` | Obsolete as a script; **no replacement yet** | It ran the external `fsck.fat`. The product has no FAT32 repair (card health checks the content, not the FAT tables). Until a Rust check and repair is designed (open question in `docs/PRODUCT_DESIGN.md`), use the operating system's own disk check (`chkdsk`, Disk Utility First Aid, `fsck.fat`) on the card. |

## Former throwaway helpers

| Helper (never in the repository) | Replaced by |
| --- | --- |
| A one-shot script that sent `initialize` and `tools/call` to the MCP server | `switch-sd-mgr games <tool>`; the stdio test in `src-tauri/tests/cli_contract.rs` for the protocol |
| `find \| sha256sum`, `diff` captures | `lab-files-capture`, `lab-files-diff` |
| `cp`/`dd` and a `jq` edit of `installed.json` for an older build | `lab-fixture-older` |
| `rm` clean-up after a lab | `lab-fixture-clean` |

## Conventions for every command that touches a card or an image

1. **Read first.** Every workflow starts with a read-only step; writes are a separate, explicit step
   (`--apply --yes`, a typed confirmation word, or `--yes`).
2. **Address a card by label, never by device letter.** Letters change on every replug. Use
   `switch-sd-mgr cards`, `card:LABEL` or `--card LABEL`.
3. **Refuse the wrong disk.** USB only; never a disk holding the main card's label (matched whatever its letter
   case) where a command writes.
4. **Write only to image copies or to a card the person named.** The base image stays read-only.
5. **Verify after every write** by reading back and hashing, and by checking NCAs against their content ids. A
   hash of empty input (`e3b0c442...`) means the read failed, never a real mismatch.
6. **Secrets stay local.** `prod.keys`, `title.keys`, tokens and `.env` are never printed, uploaded or placed in
   an artifact.
7. **No hard-coded `/dev/sdX`, no `iflag=direct`, no recursive deletes, unmount by device node.** (`platform/mod.rs`
   has a test that scans the card layer for these.)
8. **One heavy job at a time** on a small machine.
9. **Output stays small and structured**: human text by default, `--json` for the same data. Exit codes: 0 done,
   1 a problem was found or it could not be done, 2 wrong arguments. Errors have three parts (what happened, what is
   still safe, what to do), specific to the kind of error.
10. **Help tells the truth.** Every command has a one-line description and a long help with an example; a test parses
    every example and fails on a command, flag or file that no longer exists (`src-tauri/src/clihelp.rs`).

## Installing to a card without copying the image (overlay and delta)

An install changes only a few hundred MiB of a 31 GB emuMMC, so the toolkit never copies the image. The Rust side
reads the card **read-only** through a copy-on-write overlay and exports the changed 4 KiB pages as a **delta
file**; `delta-apply` is the one step that writes them, and it needs administrator rights (the one-time
`helper-install` on Linux, the operating system's prompt otherwise). A move or the removal of a game stored on the
memory card has a second, card-side step after the apply (`move_finish`, `uninstall_finish`); see
`docs/API_SURFACE.md`.

```bash
# 0. Once, on Linux, if you want no prompt: sudo switch-sd-mgr helper-install   (check with: switch-sd-mgr helper-status)
# 1. Build the delta (read-only on the card; nothing is written; takes a few minutes for a big game)
switch-sd-mgr install --image card:SWITCHTEST --keys prod.keys --package "Game.nsp" --apply --yes --delta-out ~/switch-sd-backups/deltas/game.delta
# 2. Review it: which partitions and how many bytes
switch-sd-mgr delta-info ~/switch-sd-backups/deltas/game.delta
# 3. Check the card still matches (read-only), then run every gate without writing
switch-sd-mgr delta-verify ~/switch-sd-backups/deltas/game.delta --image card:SWITCHTEST
switch-sd-mgr delta-apply ~/switch-sd-backups/deltas/game.delta --dry-run
# 4. Apply (asks you to type APPLY; writes an undo file first; verifies by read-back)
switch-sd-mgr delta-apply ~/switch-sd-backups/deltas/game.delta
# 5. If anything looks wrong, restore the card from the undo file step 4 printed
switch-sd-mgr delta-undo ~/switch-sd-backups/deltas/undo-<stamp>-game.delta --card SWITCHTEST
```

The card must be plugged in and mounted when the delta is built (the card is found by its label and its
`emummc.ini`), and must not be used on a console between steps 1 and 4: the apply refuses if any range changed.
The delta is about the size of the content copied (a 300 MB game gives a ~300 MB delta plus a temporary spill file
of the same size beside it, removed afterwards), so keep disk space for twice the game.

### How the passwordless helper works (Linux)

`sudo switch-sd-mgr helper-install` (run it once, from your own account) puts three things in place, all owned by
root so a normal user cannot edit them:

1. a copy of the program in `/usr/local/lib/switch-sd-mgr/` (your own copy is user-writable, so a sudo rule must never
   name it);
2. `/etc/sudoers.d/switch-sd-mgr`, one line that lets your account run exactly `<that copy> elevated-apply *` as root
   without a password. The rule is written to a temporary name, checked with `visudo` before it is activated and checked
   again afterwards; a rule that fails either check is removed and sudo is left as it was;
3. `/etc/udev/rules.d/99-switch-sd-mgr-read.rules`, a read-only ACL on USB disks for your account (skip it with
   `--no-udev-rule`), so building a delta needs no rights.

The elevated entry point trusts nothing it is told: it enumerates the disks again, re-runs every gate (USB only, the
delta's label, never the main card whatever label it is told to forbid, exactly one unmounted emuMMC partition, size, disk
signature, first sector, partition table, every range holding the old bytes, the delta's own hashes), saves and checks
the undo file first, writes only inside the emuMMC partition and reads everything back. It creates its files as the
invoking user and refuses a result path that is not a regular file that user owns. What the rule still allows, honestly:
anyone who can run commands as your account can write a prepared delta to an attached USB test card without a prompt,
which is exactly what you asked for. Remove it all with `sudo switch-sd-mgr helper-uninstall`; run `helper-install`
again to replace the copy when `helper-status` says it needs a one-time refresh. That is decided by a protocol number, not by builds: the copy reports it with the read-only `helper-protocol` command, the program compares it with the protocol it needs, and a copy that is older than that, lacks the `elevated-apply` entry point or cannot say is never asked to write (the write is refused in three parts with this one command). A new build of the program alone never makes the copy stale. If the removed shell helper is still installed (its sudo rule, `switch-sd-mgr-*` scripts and Python files under `/usr/local`), `helper-install` replaces its rule and deletes those files; a sudo or udev file of the same name that this program did not write is never overwritten, and `helper-uninstall` cleans up the old helper too.

## Catalog health

The audit is a toolkit command, not a script: `switch-sd-mgr catalog-audit` rates every source and alternate in `configs/sources.defaults.json` (ok / aging under 180 days / stale over a year / dead), flags sources with no healthy alternate, and lists active forks for stale ones as suggestions to review. `--detail owner/repo,...` prints licence, newest release, assets, notes and firmware mentions for specific repositories; `--only id,id` limits it; `--out FILE` also writes JSON. It needs network (set `GITHUB_TOKEN`) and never edits the catalog.

Rules for changing a source: for an overlay or homebrew `.nro`, download the candidate release and run `overlay-check` on it (a build without the `LNY2` marker is flagged by Ultrahand on current Atmosphere, whatever its version number says); read the release notes for firmware support (a sysmodule built against an old libnx can fail on newer firmware), run `plan <id>` to see which release is selected and how it installs (asset choice, `payload_info.pattern`, title ids), and prefer adding an `alt_source` over replacing the primary. An archived repository is not necessarily broken: finished tools often look "dead".

## The CLI families (`switch-sd-mgr ...`, full table in the README)

- **cards** - what is attached, by label and role.
- **overlay-check** - which overlays Ultrahand will flag as incompatible with Atmosphere 1.10+.
- **nand-\*** - read an emuMMC: `nand-info`, `nand-ls`, `nand-extract`, `nand-partition`, `nand-file-map`, `nand-map-diff`, `nand-snapshot`, `nand-snapshot-diff`, `nand-diff`. Address a card as `--image card:LABEL` (never a device letter).
- **overlay safety net** - `preflight` warns about installed overlays Ultrahand flags; `plan` lists `overlay_warnings` for a release before it installs; `update` ends with a warning if the card has any. The manifest also records `source_repo`, so `check` reports an update when the catalog now selects a different repository at the same version.
- **nca-\*** - NCAs: `nca-scan`, `nca-romfs`, `nca-decrypt`.
- **save-\*** - save containers: `save-verify`, `save-ls`, `save-read`, `save-diff`, `save-replace`, `save-edit`.
- **firmware-\*** and `firmware ...` - catalog and download, plus the offline install: `firmware-db`, `firmware-boot`, `firmware-install`.
- **delta-\***, **device-hash**, **image-\*** - the card writer and its helpers: `delta-info`, `delta-verify`, `delta-apply`, `delta-undo`, `device-hash`, `image-copy`, `image-verify`.
- **helper-\*** - the one-time passwordless card write on Linux: `helper-install`, `helper-uninstall`, `helper-status`, `helper-protocol`.
- **backup**, **preflight**, **contents**, **plan**, **check**, **update** - the card maintenance core.

## Adding a tool

1. Prototype in `scratch/`. 2. Promote it into the Rust CLI as a command (a core module plus the command in
`src-tauri/src/main.rs`, a row in `src-tauri/src/clihelp.rs` with its one-line description and example, and a row in the
README table). 3. Add a Rust test. 4. If it taught you a format, add the finding to `docs/FORMATS.md`.

## Hardware labs (Rust commands, no scripts)

The lab tooling is part of the binary, so it runs the same on every platform and needs no shell, Python or
external tool. The procedure is `.claude/skills/card-lab/SKILL.md`.

| Command | Writes | What it does |
| --- | --- | --- |
| `lab-files-capture`, `lab-files-diff` | a new manifest file only | The file-level capture of a card or folder (path, size, SHA-256, sorted; `Nintendo/` left out; key files never read) and the comparison of two manifests, exit 1 when they differ: what `find`, `sha256sum` and `diff` did by hand. |
| `lab-fake-card` | a new generated folder only | A Switch-card-shaped folder with a marker, for scenarios and fixtures that use the fake sources. |
| `lab-fixture-older`, `lab-fixture-modified`, `lab-fixture-clean` | a test card, through the journaled care writer; `--yes` on a real card | The states a lab needs (an older build, a changed file) and the clean-up that puts back exactly what the lab made and checks the baseline: what `cp`, `dd`, a `jq` edit and `rm` did by hand. |
| `lab-run` | a generated card, or with `--real --yes` a test card | A whole care lab as a scenario with every step asserted and a JSON report (`docs/TESTING.md`). |
| `lab-capture --image card:LABEL --keys FILE --out DIR [--sd ROOT]` | a new owner-only folder only | Read-only "light snapshot" of a test card for hardware labs, in about two minutes (no game data is hashed): all SYSTEM saves of the emuMMC (`saves/`), the names in the USER partition's `Contents/registered` (`user-registered.txt`), the card's `Nintendo` folder (`sd/tree.txt`, `sd/save`, `sd/private*`; the SD root is found from the card label, or pass `--sd`) and the `installed-titles` inventory. Addressed by label, refuses the main card label and an existing output folder. |
| `lab-diff --before DIR --after DIR [--json]` | no | Decoded comparison of two captures: changed saves, ns application records and index, version list, required versions, ES ticket list, NAND content database, USER content and the SD tree. The text output is the format the lab notes in `docs/FORMATS.md` use; `--json` gives the same data. |
