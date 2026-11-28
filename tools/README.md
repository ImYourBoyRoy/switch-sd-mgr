# tools/

Everything operational that is not the app itself lives here, so it is versioned, tested and found in
one place. Throwaway work goes in `scratch/` (git-ignored, owner-only); a scratch script that proves
useful is promoted into the Rust binary as a command (no new Python or shell tools: the repository guard
`src-tauri/tests/repo_policy.rs` fails on them) and added to the README command table.

```
tools/
  card/       shell and Python tools that read or write real cards and images (Linux)
scratch/      git-ignored: spikes, extracted saves, test fixtures, per-task workspaces
```

## Conventions (enforced by `scripts/tests/card-tools.test.mjs` and the Rust tests)

1. **Read first.** Every workflow starts with a read-only step; writes are a separate, explicit step
   (`--apply --yes`, a typed confirmation word, or `--yes`).
2. **Address a card by label, never by device letter.** Letters change on every replug. Use
   `switch-sd-mgr cards` or the `lib/cards.sh` helpers (`resolve_partition`, `resolve_disk`).
3. **Refuse the wrong disk.** USB only; never a disk holding the main card's label where the tool writes.
4. **Write only to image copies or to a card the person named.** The base image stays read-only.
5. **Verify after every write** by reading back and hashing (`hash-device.py`), and by checking NCAs
   against their content ids. A hash of empty input (`e3b0c442...`) means the read failed.
6. **Secrets stay local.** `prod.keys`, `title.keys`, tokens and `.env` are never printed, uploaded or
   placed in an artifact.
7. **No hard-coded `/dev/sdX`, no `iflag=direct`, no recursive deletes, unmount by device node.**
8. **Never edit a script while it runs** (bash reads scripts incrementally).
9. **One heavy job at a time** on a 14 GiB machine.
10. **Output stays small and structured**: human text by default, `--json` for the Rust CLI.

## `tools/card/`

| Tool | Needs root | Writes | What it does |
| --- | --- | --- | --- |
| `lib/cards.sh` | - | - | Shared helpers: label lookup, USB and main-card checks, unmount, confirm, hashing. |
| `hash-device.py` (**DEPRECATED**: use `switch-sd-mgr device-hash`) | no | no | SHA-256 of a file or device range with the cache dropped; `--consistency` re-reads a region with direct I/O to detect unstable reads. |
| `copy-image-verified.sh` | no | a new image file | Sparse copy of an image, proven identical by hash; refuses to overwrite; checks free space. |
| `verify-image-on-card.sh` | no (read ACL) | no | Compares an emuMMC image with partition 2 of a card, byte for byte. |
| `prepare-testsd.sh` | yes | the whole card | Partitions a spare card like a Hekate card (FAT32 + emuMMC), writes an image, verifies it. Wipes. |
| `patch-card-boot-regions.sh` | yes | 8 MiB (BOOT0/BOOT1) | Copies only the boot regions of an image onto a test card and verifies them. |
| `repair-sd-fat.sh` | yes | the FAT file system | Saves the FAT metadata, runs `fsck.fat -a` (optionally `-y`), re-checks, remounts. |
| `apply-delta.sh` (+ `apply-delta.py`) (**DEPRECATED**: use `switch-sd-mgr delta-apply` / `delta-undo`, which run the same gates in Rust on every platform and replace the sudo script with the operating system's own prompt) | yes | the card's emuMMC partition, only the ranges of a delta | Applies a delta file built by `install --delta-out` to a test card: refuses unless the card is the one the delta names (label, size, disk signature, first sector), is USB, is not the main card, partition 2 is the emuMMC (type 0xe0) and is unmounted, and every range still holds exactly the old bytes; writes an owner-only undo file first, writes only the listed ranges inside the partition, reads back and hashes. The undo file is itself a delta: apply it with the same script to restore the card. |
| `install-sudo-helpers.sh` | yes (once) | `/usr/local`, `/etc/sudoers.d` | Installs root-owned copies of the four root-needed scripts and a passwordless rule for exactly those commands; `--remove` undoes it. |
| `99-switch-sd-mgr-read.rules` | install once | no | udev rule: read-only raw access to USB disks for one user. |

## Installing to a card without copying the image (overlay and delta)

> Status 2026-11-27: the steps below use the legacy script, which is still what the desktop app, the MCP server and the queue call (through the sudo helper) and what every real-card lab so far used. The Rust `switch-sd-mgr delta-apply` / `delta-undo` commands run the same gates and are the intended replacement, but have not yet been the writer in a real-card lab. A move or the removal of a game stored on the memory card has a second, card-side step after the apply (`move_finish`, `uninstall_finish`); see `docs/API_SURFACE.md`.

An install changes only a few hundred MiB of a 31 GB emuMMC, so the toolkit never copies the image and never
writes a card itself. The Rust side reads the card **read-only** through a copy-on-write overlay and exports the
changed 4 KiB pages as a **delta file**; `apply-delta.sh` is the one user-run, sudo step that writes them.

```bash
# 1. Build the delta (read-only on the card; nothing is written; takes a few minutes for a big game)
switch-sd-mgr install --image card:SWITCHTEST --keys prod.keys --package "Game.nsp" --apply --yes --delta-out ~/switch-sd-backups/deltas/game.delta
# 2. Review it: which partitions and how many bytes
switch-sd-mgr delta-info ~/switch-sd-backups/deltas/game.delta
# 3. Check the card still matches (read-only)
switch-sd-mgr delta-verify ~/switch-sd-backups/deltas/game.delta --image card:SWITCHTEST
# 4. Apply (asks you to type APPLY; writes an undo file first; verifies by read-back)
sudo bash tools/card/apply-delta.sh SWITCHTEST ~/switch-sd-backups/deltas/game.delta
# 5. If anything looks wrong, restore the card from the undo file the script printed
sudo bash tools/card/apply-delta.sh SWITCHTEST ~/switch-sd-backups/deltas/undo-<stamp>-game.delta
```

The card must be plugged in and mounted when the delta is built (the card is found by its label and its
`emummc.ini`), and must not be used on a console between steps 1 and 4: the apply refuses if any range changed.
The delta is about the size of the content copied (a 300 MB game gives a ~300 MB delta plus a temporary spill file
of the same size beside it, removed afterwards), so keep disk space for twice the game.

## Catalog health

The audit is a toolkit command, not a script: `switch-sd-mgr catalog-audit` rates every source and alternate in `configs/sources.defaults.json` (ok / aging under 180 days / stale over a year / dead), flags sources with no healthy alternate, and lists active forks for stale ones as suggestions to review. `--detail owner/repo,...` prints licence, newest release, assets, notes and firmware mentions for specific repositories; `--only id,id` limits it; `--out FILE` also writes JSON. It needs network (set `GITHUB_TOKEN`) and never edits the catalog.

Rules for changing a source: for an overlay or homebrew `.nro`, download the candidate release and run `overlay-check` on it (a build without the `LNY2` marker is flagged by Ultrahand on current Atmosphere, whatever its version number says); read the release notes for firmware support (a sysmodule built against an old libnx can fail on newer firmware), run `plan <id>` to see which release is selected and how it installs (asset choice, `payload_info.pattern`, title ids), and prefer adding an `alt_source` over replacing the primary. An archived repository is not necessarily broken: finished tools often look "dead".

## The CLI families (`switch-sd-mgr ...`, full table in the README)

- **cards** - what is attached, by label and role.
- **overlay-check** - which overlays Ultrahand will flag as incompatible with Atmosphere 1.10+.
- **nand-\*** - read an emuMMC: `nand-info`, `nand-ls`, `nand-extract`, `nand-partition`, `nand-file-map`, `nand-map-diff`, `nand-snapshot`, `nand-snapshot-diff`, `nand-diff`. Address a card as `--image card:LABEL` (never a device letter).
- **overlay safety net** - `preflight` warns about installed overlays Ultrahand flags; `plan` lists `overlay_warnings` for a release before it installs; `update` ends with a warning if the card has any. The manifest also records `source_repo`, so `check` reports an update when the catalog now selects a different repository at the same version.
- **nca-\*** - NCAs: `nca-scan`, `nca-romfs`, `nca-decrypt`.
- **save-\*** - save containers: `save-verify`, `save-ls`, `save-read`, `save-diff`, `save-replace`.
- **firmware-\*** and `firmware ...` - catalog and download, plus the offline install: `firmware-db`, `firmware-boot`, `firmware-install`.
- **backup**, **preflight**, **contents**, **plan**, **check**, **update** - the card maintenance core.

## Adding a tool

1. Prototype in `scratch/`. 2. Promote it here (or into the Rust CLI) with the conventions above.
3. Add it to this catalog and, for a CLI command, to the README table. 4. Add a test (Rust unit test,
or a rule in `card-tools.test.mjs`). 5. If it taught you a format, add the finding to `docs/FORMATS.md`.

## Hardware labs (Rust commands, no scripts)

The lab tooling is part of the binary, so it runs the same on every platform and needs no shell, Python or
external tool.

| Command | Writes | What it does |
| --- | --- | --- |
| `lab-capture --image card:LABEL --keys FILE --out DIR [--sd ROOT]` | a new owner-only folder only | Read-only "light snapshot" of a test card for hardware labs, in about two minutes (no game data is hashed): all SYSTEM saves of the emuMMC (`saves/`), the names in the USER partition's `Contents/registered` (`user-registered.txt`), the card's `Nintendo` folder (`sd/tree.txt`, `sd/save`, `sd/private*`; the SD root is found from the card label, or pass `--sd`) and the `installed-titles` inventory. Addressed by label, refuses the main card label and an existing output folder. |
| `lab-diff --before DIR --after DIR [--json]` | no | Decoded comparison of two captures: changed saves, ns application records and index, version list, required versions, ES ticket list, NAND content database, USER content and the SD tree. The text output is the format the lab notes in `docs/FORMATS.md` use; `--json` gives the same data. |

## Deprecated: Python and the lsblk dependency

`apply-delta.{sh,py}` and `hash-device.py` are replaced by the Rust commands `delta-apply`, `delta-undo` and
`device-hash` (every gate and every test case ported: see `core/deltaapply.rs`, `core/cardapply.rs` and
`platform/`), and `switch-sd-mgr cards` no longer runs `lsblk` (Linux reads sysfs, udev and the mount table;
macOS parses `diskutil -plist`; Windows uses the Win32 disk APIs). The old scripts stay until the Rust path
has been used on a real card on each platform, then they are removed with their node tests. The one-time
`install-sudo-helpers.sh` rule applies to the old script only; the Rust command asks for rights through
polkit, `sudo` or the platform prompt instead (set `SWITCH_SD_MGR_ELEVATE=pkexec|sudo|sudo-n|none` to force
a method).
