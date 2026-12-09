# Toolkit roadmap: maintaining a modded Switch end to end

Goal: one trustworthy toolkit that keeps a Switch and its SD card up to date, backed up and healthy,
with the care of an official suite. Humans use the GUI, automation uses the CLI, and both call the
same engine. Status key: **done** (in the tree and tested), **partial**, **planned**.

## Safety rules every feature must follow

1. **Read first.** Every workflow starts with a read-only scan (`preflight`, `check`, `plan`). Writes are a second step.
2. **No write without a verified backup.** A card-modifying workflow refuses to run until a checksum-verified backup of the affected folders exists, or the user explicitly overrides it.
3. **Stage, verify, commit, roll back.** Files are staged and hashed, committed in one transaction, and restored if anything fails.
4. **Protected data.** `Nintendo/`, emuMMC and raw partitions are never deleted or rewritten by routine updates. Destructive actions on them need a typed confirmation naming the target.
5. **Secrets stay local.** `prod.keys`, `title.keys`, tokens and `.env` are never uploaded, zipped into shareable output or logged. Backups containing them are created owner-only.
6. **Trust downloads.** HTTPS to approved hosts, size limits, SHA-256 where the release provides one, no silent fallbacks to unverified mirrors.
7. **Say what is not known.** Output states its limits (for example "version not readable from the card") instead of guessing.
8. **Fake disks for tests, a labelled test card for proof.** Automated tests never touch a real card: `scripts/make-fake-sd.mjs`, injected volume probes, in-memory worlds and replays of console captures cover every card feature. Behaviour on a real console is proven only on a dedicated test card, addressed by label, in a hardware lab (see `.claude/skills/card-lab/SKILL.md`); the main card is never written.

9. **Tools live in the project.** Every helper is a CLI command of the Rust program (`tools/README.md` maps the former shell and Python card tools to their commands and holds the conventions: address cards by label, USB-only, refuse the main card, verify after every write); throwaway work goes in `scratch/`. A bug found while using a tool becomes a fix plus a guard test.
10. **Only one step writes a card.** Installs, removals, moves and fixes run on a read-only copy-on-write overlay (`core/overlay.rs`; the base is opened read-only, so no bug can modify a card) and produce a delta file. The apply step writes it, after checking the card's identity and that every range still holds the exact old bytes, with an undo file written first and a read-back hash after. There is one implementation of that step: the Rust `delta-apply` / `delta-undo` engine, which the command line, the GUI, the MCP server and the queue all use; on Linux it is passwordless after the one-time `sudo switch-sd-mgr helper-install`, elsewhere the operating system asks. (The real-card labs so far used an earlier shell and Python helper with the same gates; it has been removed and the Rust writer has yet to be proven in a lab.) Two operations also change the mounted card's own files directly, a move and the removal of a game stored on the memory card; their card-side half runs in a finish step after the delta is applied (`core/finishjournal.rs`).

## Capability map

| Area | Capability | Status |
| --- | --- | --- |
| Updates | Atmosphere, Hekate and homebrew from release catalog, ordered core first | done |
| Updates | Correct asset choice (Hekate Nyx zip, optional `fusee.bin`, `asset_pattern`/`extra_assets`) | done |
| Updates | Scoped clean install with `.bak` snapshot (`clean_paths`), user data never purged | done |
| Updates | Merge of the user's `.ini` settings into the release's config (new options arrive, removed ones kept as comments) | done |
| Updates | Transactional install with rollback, staging and manifest | done |
| Updates | Dry-run `plan` that lists what an archive would install and which user-edited files it would replace | done |
| Updates | New upstream config keys merged from `atmosphere/config_templates` without touching user values | done |
| Updates | `pkg3=` migration from `fss0=` | done |
| Updates | Audit of `atmosphere/contents` against the catalog and target firmware, with reversible quarantine: `contents list/audit/quarantine/restore` | done (CLI) |
| Updates | Overlay safety: `preflight` warns about overlays Ultrahand flags for Atmosphere 1.10+, `plan` lists `overlay_warnings` before a release installs, `update` warns afterwards; the manifest records `source_repo` so `check` reports a changed source at an equal version | done |
| Catalog | `catalog-audit`: ok / aging / stale / dead rating of every source and alternate, uncovered sources, fork suggestions | done (CLI) |
| Cards | `--image card:LABEL` for every nand/firmware command; `nand-snapshot` / `nand-snapshot-diff` | done (CLI) |
| Cards | Install via overlay and delta: `install --delta-out`, `delta-info`, `delta-verify`, apply with undo (`delta-apply`) | Rust `delta-apply` / `delta-undo` proven on `SWITCHTEST` (2026-11-28); stale-byte undo is refused after console use |
| Games | `installed-titles`: applications, updates, DLC, content and tickets read from an emuMMC and cross-checked (ns records, content DB, version lists, ES) | done (CLI, NAND storage; SD-stored titles need the SD seed) |
| Games | `nsp-inspect` / `package-survey`: NSP, NSZ, XCI, XCZ headers, tickets and meta NCAs; surveyed 530 packages | done (CLI) |
| Games | `install-plan` and `uninstall-plan`: refusal rules and removal planning (read-only); dry run over 530 library packages | done (CLI, API, MCP, GUI) |
| Games | Offline NSP/NSZ/XCI/XCZ install and uninstall into an emuMMC (NAND storage and the memory card), `install`, `uninstall` | done; installs by this tool start and move on the real console (proven 2026-11-27); uninstall steps for a DLC, an update, a base-only game on console storage and on the card and the cascade are lab-confirmed, add-ons or updates on the card and ticket removal are not |
| Games | Move a game between console storage and the memory card: `move-plan`, `move`, `move-repair` (`core/mover.rs`), the finish step `move_finish` | done; proven on the real console and card (Quest, Big Pharma, Stencil Art, interrupted move repaired); GUI "Move back" is the undo; `move-repair` takes plain choice names (`keep-on-console`, `finish-move-to-card`, `keep-on-card`, `finish-move-to-console`; the old `forward` / `back` still work) and has CLI, Tauri command and MCP faces but no screen yet |
| Games | Removal with protection: optional NSP export first (verified), a confirmation naming every game, bulk removal in one delta, the memory-card finish step `uninstall_finish` | done in the API, GUI and MCP; proven on the real card (ASTRONEER export-first, Stencil Art finish); the command line `uninstall` is image-only |
| Games | Persistent resumable queue (`core/queue.rs`; `queue-add/list/run/clear`); installs, removals and moves | done (CLI and GUI; the GUI cannot add jobs) |
| Games | Package library and update planner (`library-scan`, `library-plan`, docs/LIBRARY.md); card health, space map and advisor (`card-health`); title metadata (`title-info`); NSP export (`nsp-export`) | done |
| Games | Install space check (needed, free, over by, deselect to fit) | done (API, GUI) |
| Updates | Compare an existing card with releases by hash (`plan`), including RCM loader slots | done |
| Updates | Adopt an existing card: write a manifest from what `plan` found, so later updates track versions | planned |
| Updates | Version pinning and rollback to a known-good set (important for older firmware) | planned |
| Updates | RCM loader (USB dongle) payload refresh, compare payload hash with upstream digest | partial (mirror exists; hash compare is manual) |
| SD health | Read-only preflight: filesystem, cluster size, free space, fill level, boot entries, leftovers, patching method, emuMMC config, backups | done |
| SD health | Real-capacity test (write/verify whole card, counterfeit detection) | planned |
| SD health | Archive-bit check/fix on Windows, stale file cleanup with preview | planned |
| Backup | Core-folder backup to a local folder with space check, checksum manifest, verify, owner-only permissions: `backup create/verify` | done (CLI) |
| Backup | Restore with preview and rollback | partial (GUI) |
| emuMMC | Inspect `emummc.ini`, detect partition-based vs file-based, verify target paths | done (read-only) |
| emuMMC | Image backup of the raw partition with hash and split, verify, restore | planned (needs privileged raw access; guided workflow first) |
| emuMMC | Create, move, convert, resize | planned (guided through Hekate; the toolkit validates before and after) |
| Firmware | Read the installed firmware version from a NAND dump or emuMMC (read-only, decrypts SYSTEM with the console's own keys): `nand-info` | done (CLI; GUI planned) |
| Firmware | Catalog, SHA-256-verified download to `SD/firmware`, comparison with the installed version, quoted Atmosphere notes: `firmware list/check/download` | done (CLI; GUI still uses its own catalog) |
| Firmware | Offline install into an emuMMC from the PC (instead of Daybreak) | done on an image file: all five stages proven on real hardware (see below); not offered for a card in the GUI, API or MCP (the app can plan it and read the installed version); on the delta writer: planned |
| Firmware | CLI parity and a pre-flight for the update path (emuMMC first, fuse awareness, Daybreak option for the card's filesystem) | planned |
| Remote | Legacy SSH/SFTP transfer | Exists for a host running SSH; it is not a Switch 1 feature |
| Remote | FTP file transfer to a Switch 1 homebrew server | Owner-approved direction (2026-11-29), not implemented; choose one maintained default and keep setup copy brief |
| Remote | Switch-side companion (sysmodule or overlay) exposing status and file operations over network/USB | exploratory |
| Automation | CLI with stable `--json` and exit codes | done |
| Automation | MCP server (`switch-sd-mgr mcp`) over the shared `core/api.rs` layer: 21 read-only tools (cards, installed titles, plans, library, card health, package and delta inspection) and, with `--allow-write`, 10 plan-confirmed tools (install, uninstall, bulk uninstall and its finish, fix, move, half-move repair and the move finish, helper-based apply, NSP export); path allow-list. Exact list in docs/API_SURFACE.md | done (CLI/stdio); no queue tool |
| Automation | Scheduled update and extra-content runs from several sources with pins, dry run first | planned (the library planner and queue exist; nothing runs on a schedule) |
| GUI | Tauri commands `cmd_games_*`, `cmd_queue_*`, `cmd_keys_status` over the same API (`commands/games.rs`) and the game manager screens on them (My Games, Add games, Update my games, Make room, Card health, Backups and undo, Waiting list; docs/UX.md) | done; the in-memory mock is only for browser development and tests; Windows and macOS builds compile but card writing is Linux only |

## Facts to establish for any real update

- Console model and fuse state (Erista unpatched, Mariko, Lite, OLED, modchip). The update path and payload choice depend on it; FuseCheck is in the catalog.
- Which system holds the old firmware: sysMMC or emuMMC. Update the emuMMC first; avoid burning sysMMC fuses unintentionally.
- Firmware version the console runs now versus what the installed Atmosphere supports. Atmosphere 1.12.2 supports firmware up to the 23.x series per its release notes.

## Watch list (review licences before borrowing any code)

- `26zl/switchsd` (MIT, created 2026-11-22): set up, check, back up and migrate Hekate/Atmosphere cards on macOS, Linux and Windows. Closest neighbour; worth reading for ideas.
- `dominatorul/emuMMC-DDR200` (GPL-2.0): experimental DDR200 SD bus speed for emuMMC. Hekate's own DDR200 support is still described as experimental; do not enable by default.
- `brynchess/NANDuNX`: restoring a NAND backup to larger storage.
- `Ludwigmk/ffusee`: fusee reading an alternate emuMMC ini; relevant to multi-emuMMC setups.

## Spike: installing firmware into an emuMMC from the PC

Evidence comes from a real before/after pair (21.2.0 image vs the same emuMMC after Daybreak installed 23.5.0), compared read-only with `nand-diff` and `nand-extract`.

What an install changes in the emuMMC:

1. **`Contents/registered`**: about 219 NCAs added, 215 removed. Writing these needs BIS XTS encryption plus FAT32 writes that keep Horizon's folder layout and archive attribute.
2. **System content meta database** (`/save/8000000000000120`, a DISF save container). The payload is an `IMKV` key-value list that is readable in place. The update replaced 110 old-version records with 112 new-version ones (119 to 121 entries) and changed no value in place. 218 of the 329 content ids in it are exactly the added NCAs, so the records can be derived from the firmware files. The container still needs its journal handled, hash tree rebuilt and header CMAC re-signed (`save_mac_key` is in prod.keys).
3. **Boot packages** (BCPKG2 normal and safe-mode partitions, 179 and 230 of 512 blocks). Expected to come from the package2 NCAs inside the firmware.
4. **About 35 other saves** changed, most likely because Horizon touched them while booting afterwards; unverified.

**Stage 1 result (done, read-only):** `firmware-db` regenerates the database records from the `*.cnmt.nca` files of the firmware package and reproduces all 121 records Daybreak wrote byte for byte, and the rebuilt `IMKV` block equals the real one. A value is the CNMT body without hashes, with the meta NCA itself added as the first content record; system updates also carry their extended data.

**Stage 2 result (done, read-only):** `firmware-boot` shows that the BCPKG2 partitions are stored unencrypted and hold exactly: 0x4000 zero bytes, then `nx/package2` of the boot image package, then whatever was there before (a real install writes only the package region, so the safe-mode partitions keep 20,402 stale bytes after it). All four partitions of the live emuMMC match the `081b`/`081c` packages byte for byte and none match `0819`/`081a`; that also explains the 179 and 230 changed 16 KiB blocks. Open item: choosing the variant automatically. The titles map to hardware generations as `0819`/`081a` Erista and `081b`/`081c` Mariko (from memory, not verified against Atmosphere's source here); the console's PRODINFO `ConfigurationId1` does not name the model, and the old package2 shares no content with either candidate (it is encrypted per version), so for now the hardware is an explicit input.

**Stage 3 result (done, offline, on extracted saves):** `core/savefs.rs` reads the `DISF` save container (remap, duplex A/B, journal, IVFC tree, allocation-table file system) and can commit a replaced file. On the real 21.2.0 and 23.5.0 copies of `/save/8000000000000120`: `save-verify` validates the header hash, the header signature with the console's own `save_mac_key`, and every integrity block of both; and `save-replace` applied to the 21.2.0 save with the new database file reproduces the real 23.5.0 save byte for byte except for the commit id (Horizon draws it at random; the toolkit derives it from the new master hash, which makes the output deterministic) and the header hash and signature that depend on it. The merge rule (replace every database entry whose title id appears in the firmware package, keep all others) also reproduces Daybreak's 12,264-byte file exactly. The input save is never modified. Known limits: one-block files only, free-list head must not be a multi-block range node, save versions below 0x50000 only; all three are refused with a clear error. The real-data test runs only when `SWITCH_SD_MGR_TEST_SAVES` points at private files (`before`, `after`, `mac_key`), which are never committed.

**Stage 2b finding (BOOT0 and BOOT1, read-only):** the emuMMC's BOOT0/BOOT1 regions (the 8 MiB before the GPP in the raw partition) also change during a firmware install, which stage 2 did not cover. What is derivable: BOOT0 holds `nx/package1` byte for byte at +0x100000 and +0x140000. What is not: BOOT0 holds four BCT slots (0 and 2 from the normal boot image package, 1 and 3 from the safe-mode one), and in each about 176 bytes (0x450-0x4fa, 0x4fc-0x4ff, one byte at 0x210) are zero in the firmware file but high-entropy in the console's BCT and different after every update; that looks like per-console signing data that cannot be generated offline. BOOT1 and BOOT0+0x180000 hold further package1 variants that were not matched. **Correction found on real hardware (TESTSD boot test):** the working assumption below was wrong. Hekate reads package1 from the emuMMC's own BOOT0 to choose keys for the package2 it loads, so an emuMMC with a new package2 and the old package1 fails with "pkg2 decryption failed! pkg1/pkg2 mismatch". Package1 is fully derivable and is now written: the normal `nx/package1` at BOOT0+0x100000 and +0x140000, the safe-mode one at BOOT1+0x0 and +0x40000 (verified byte for byte against a real post-Daybreak emuMMC; the same package1 and BCT serve both hardware variants, only package2 differs). The BCT slots are still not generated, because Hekate does not use them when booting an emuMMC. `firmware-install --apply --boot-only` brings an older image up to date.

**Stage 4 result (done, on a copy of the 21.2.0 image):** `firmware-install` plans (read-only, works on any image or device) and, with `--apply --yes`, installs a firmware into an image copy: new NCAs as archive-bit directories, replaced NCAs removed, the content database rebuilt through the save writer, boot packages written. Planned on the real 21.2.0 image it gave exactly Daybreak's numbers (219 added, 215 removed, database 119 to 121 entries). After applying to the copy the image reads as 23.5.0, the four BCPKG2 partitions and the NCA attribute counts equal the live emuMMC's, and a file-level comparison with the live 23.5.0 emuMMC shows no NCA that is missing or extra; the only differences are the first-boot system saves, `PRF2SAFE.RCV`, our rebuilt database save (different commit id), and two NCAs that are damaged in the live emuMMC (below). Not written: BOOT0/BOOT1 and system saves other than the database (see 2b). Memory use is small (a 4 MiB block cache); run one heavy job at a time on a 14 GiB machine.

**Integrity lesson from the rehearsal:** an NCA's content id is the first 16 bytes of its SHA-256, so a genuine NCA hashes to its own name. The installer therefore verifies every package NCA and every NCA already in the image against its id, and replaces any that fail, instead of trusting file names. This caught a real problem: the user's SD card (64 KiB clusters) has FAT cross-links (`fsck.fat -n` reports a dirty bit, a garbled `atmosphere/contents/010000000000bd00/FLAGS` directory, and shared clusters). Clusters of the card's `firmware` folder were shared with other files, so the folder's contents changed depending on who wrote last, and Daybreak installed two damaged small system programs (`0100000000000010`, `0100000000000046`, one 64 KiB cluster each) into the live emuMMC. The publisher's zip (SHA-256 checked against the release digest) and the rehearsal image contain the genuine files. Rule for every later step: never read install sources from a card with an unclean file system; download to the PC, verify, and check hashes after every write.

**Stage 5 result (done, real hardware):** a 58 GiB test card was partitioned like a Hekate card (FAT32 plus a raw emuMMC partition), the rehearsal image (21.2.0 base plus the offline install) was written to the emuMMC partition and read back identical, a minimal Atmosphere/Hekate kit was staged with the toolkit, and the console booted it through Hekate's emuMMC entry to the Home menu on firmware 23.5.0. The first attempt failed with "pkg2 decryption failed! pkg1/pkg2 mismatch" because the emuMMC's BOOT0 still held the old package1; writing the package1 copies fixed it, and the BCT slots (not generated) turned out not to matter for an emuMMC boot. Because the base was a copy of the user's own emuMMC, the result keeps that emuMMC's settings and user data; a factory-fresh first-run setup would need "Initialize Console" inside the emuMMC or a different base image. Not tested: game launching (the test card has no games or patches).

Lessons that are now rules: write only to image copies or to a card the user named; verify every NCA against its content id; hash read-backs with plain reads (this `dd` cannot read with direct I/O); never edit a script while bash is running it; unmount before pulling a card; run one heavy job at a time on a 14 GiB machine.

Rehearsal safety: the 21.2.0 base image is read-only and is never written; all rehearsal writes go to a verified copy (`rehearsal/work-from-21.2.0.img`).

Staged plan: (1) database records, done; (2) boot packages, done; (3) save container writer, done; (4) install rehearsal on an image copy, done; (4) write NCAs into a copy of the old image with Horizon's folder and archive-bit layout and diff the result with the live 23.5.0 emuMMC; (5) only then a console boot test, after a fresh image backup.

**Stage 6 (built 2026-12-01, not yet run on a card): the install through the delta writer.** `core/emmcfw.rs` runs the same writes as stage 4 (`fwinstall::apply_on`) on a copy-on-write overlay over the card (opened read-only) whose window is BOOT0 (8 MiB before the GPP) to the end of the GPP, exports the changed pages as a delta, and lets the existing card writer apply it (label and identity checks, the old bytes of every range, an undo file first, read-back). Which boot image packages the emuMMC uses is no longer an input: `fwinstall::discover_boot_titles` compares the package2 in the emuMMC's normal and safe-mode boot partitions with the `nx/package2` of each registered boot image package (0819/081b and 081a/081c) and accepts exactly one match per partition, which also settles the open item of stage 2 without trusting the remembered mapping of titles to hardware. After the write the card is read back (every range, the installed version, the four BCPKG2 partitions). Commands: `games emummc-firmware`, MCP `emummc_firmware`, `cmd_emummc_firmware`. **Unproven:** the delta route itself on a real card or on an image copy (no keys and no images on the build server, so no CI test builds a synthetic emuMMC); the byte-for-byte equality of the delta route with the proven in-place install on a rehearsal copy is a manual comparison the owner runs (docs/TESTING.md, "The emuMMC firmware lab").

**Stage 7 (built 2026-12-01): the restore from a backup image.** `core/emmcrestore.rs` is the way back for stage 6 and for any emuMMC change: it puts a card's emuMMC partition back from a backup image (the raw dd of the partition) as a delta through the same one card writer, so it is undoable with the same `delta-undo`, and it needs no keys. The partition window is the one 0xE0 partition of the card's MBR (a file-based emuMMC is refused); the card and the image are compared in full, read-only, in 4 MiB chunks by two reader threads (the whole image is hashed on the way, so its `.sha256` file is checked for free); only the differing 4 KiB pages, merged into ranges, are written; every written range is read back and compared with the image. Commands: `games emummc-restore`, MCP `emummc_restore`, `cmd_emummc_restore`; the contract is in `docs/API_SURFACE.md`, the decisions in `docs/DESIGN_SD_CARE.md` section 30, the lab in `docs/TESTING.md`.


Superseded note: the record layout beyond the content ids was unverified when the spike began; stage 1 settled it.

Still not verified: the record layout beyond the content ids, which saves are actually required, and whether a generated database boots. Any real test must run on a copy of the old image first, then be compared with the known-good 23.5.0 result, and only then be tried on the console after a fresh image backup. Verdict: feasible but a large build with a real brick-the-emuMMC risk; Daybreak stays the supported path.

## Platform verification (card layer)

The card layer (`src-tauri/src/platform/`, `core/deltaapply.rs`, `core/cardapply.rs`) is Rust only; the GUI, MCP and queue do not use it yet (see rule 10). Verification status:

| Platform | Enumeration | Raw read | Guarded write | Elevation | Status |
| --- | --- | --- | --- | --- | --- |
| Linux | sysfs + udev database + mount table (`lsblk` only as a fallback without udev) | whole disk, read-only | the emuMMC partition node opened `O_EXCL` (fails if mounted), bounds-checked | `pkexec`, `sudo -n`, `sudo` | **verified on this project's machine**: `cards` identical to `lsblk`; apply and undo byte-identical on a card-sized image; every refusal path; dry run against the real cards read-only |
| macOS | `diskutil list/info -plist`, hand-written plist parser | `/dev/rdiskN`, sector-aligned reader | the raw partition node after `diskutil unmountDisk` | `osascript ... with administrator privileges` | **compiles** for x86_64 and aarch64 (`cargo check --target`), parsing unit-tested on recorded samples; **not run on a Mac** |
| Windows | Win32: `IOCTL_STORAGE_QUERY_PROPERTY` (USB bus), volume APIs, MBR when readable | `\\.\PhysicalDriveN`, sector-aligned reader | the physical drive with extended DASD I/O after proving no mounted volume overlaps the emuMMC window | `ShellExecuteEx runas` (UAC) | **compiles** (`x86_64-pc-windows-gnu`), pure parts unit-tested; **run on Windows Server 2026-12-06** with `SWITCHTEST` forwarded by PeriWire: `cards` (after the size fix: geometry IOCTL, no read access needed), `games care-status` and the real `lab-run care-install` (12 of 12 steps, card equal to its baseline before and after the undo); the raw emuMMC write and the UAC prompt are **not run on Windows yet** |

How to verify on a Mac or a Windows PC (read-only first):
1. Build `switch-sd-mgr` and run `switch-sd-mgr cards`: the test card must appear with its label, its FAT
   partition and an emuMMC partition. On Windows the emuMMC flag needs an administrator shell; without it the
   card is listed without that flag and `delta-apply` (which reads the partition table itself) is the authority.
2. `switch-sd-mgr delta-verify FILE --image card:LABEL` against a delta built for that card.
3. `switch-sd-mgr delta-apply FILE --dry-run`: every gate must pass and it must report the ranges it would write.
4. Only then apply a delta that changes nothing important to a **test** card, keep the undo file, and run
   `switch-sd-mgr delta-undo UNDO_FILE`; the card must read back identical (`device-hash` of the window before
   and after).
To cross-compile check from Linux without a SDK: the platform sources compile in a tiny crate with a stub of
the two traits they need (see how `scratch/platform-check` is built in the card-layer report) with
`cargo check --target x86_64-pc-windows-gnu --target aarch64-apple-darwin`; install the targets for the pinned
toolchain first (`rustup target add --toolchain 1.100.0 ...`).
