# Todos

Open work for the offline install toolkit. Status words: **next**, **in progress**, **later**, **done**.

## Requested

- **done (NAND storage)** Create an NSP from an installed application: `nsp-export` rebuilds base, update and DLC with tickets and certificates, streams NCAs read-only and verifies every hash; proven byte-identical to the library NSPs for Pokemon Quest and Cafe Mix. SD-stored titles follow with the SD storage work.
- **in progress** Build the uninstaller (remove a DLC, an update or a whole game, with records, tickets and files consistent). `uninstall-plan` exists (core/uninstallplan.rs); the write path waits for the save writer and the console uninstall labs. Proven later by installing then uninstalling on a rehearsal image and comparing.
- **done (image files, NAND USER)** Installer write path: `install` (core/installer.rs, titleops.rs) installs NSP/XCI packages with plain NCAs into an emuMMC image file; records are byte-identical to the real card's (see docs/FORMATS.md), exports round-trip byte-identical, consistency checks before and after. **Next** SD-card target, compressed sources, hardware boot test of an image installed this way.
- **done (image files, planning + write)** `uninstall`: records, tickets and content removal with an install-then-uninstall round trip back to the original USER file map; steps stay `lab_verified: false` until the console uninstall labs.

## Product contract (user, 2026-11-27)

Kid friendly, mother approved. Fully Rust (zero Python, no shipped shell tools, no external tools required), platform agnostic (Linux, Windows, macOS), a 10/10 design. The contract is `docs/PRODUCT_DESIGN.md`; every item below is built against it.

- **in progress** Rust-only cross-platform card layer (device enumeration, guarded raw write, OS elevation prompts, `delta-apply`/`delta-undo`/`device-hash`) replacing tools/card apply-delta and hash-device; then port prepare-card, image backup/restore, boot-region patch, FAT repair/health to Rust and delete tools/card/*.sh and *.py.
- **done** Lab tools ported to Rust (`lab-capture`, `lab-diff`), `tools/lab` and `tools/research` removed, CI guard against Python and unlisted shell scripts (`src-tauri/tests/repo_policy.rs`; `tools/card` stays allow-listed until its port lands).
- **done (core)** Core must-haves: compressed sources in the installer (NSZ/XCZ stream through the NCZ reader into the NAND and SD write paths, hashed against the content id; XCI installs only its `secure` partition; planner and CLI accept them), `core/queue.rs` persistent resumable queue (crash injected at every checkpoint in tests), `core/cardhealth.rs` health check, space map, advisor and half-moved-game repair plans, `core/moveplan.rs` move model, `core/mover.rs` move and move-repair apply. **Open:** GUI. (Queue `Move` and `Uninstall` items now run: build, apply, finish on the card.)
- **in progress** GUI foundation: `docs/UX.md`, design system and component kit, shell with new navigation, My Games / Add games / Update my games / Make room / Card health / Backups and undo against a typed adapter (mock first, real when the API lands).
- **done** Move proven end to end: a game installed by our installer (base + update + DLC) moves NAND -> SD like a native install after two fixes (patch extended data in content DB entries; FAT folder normalization). `move` apply and `move-repair` are implemented (`core/mover.rs`, see docs/FORMATS.md 'Move apply'); the card-health placeholder-directory false warning is fixed.
- **done (earlier note)** Move lab (SD -> NAND base-only, NAND -> SD base+update): found and fixed the cause of 'Corrupted data has been detected' (patch extended data missing from DBI-style content database entries); a repaired Cafe ReMix moved to the SD. Quest (base+update+DLC) moved on the console; `move`/`move-repair` implemented and card-health ignores empty placeholder directories.
- **was: needs the user** One console lab for Move (Data Management > Move Data Between System / microSD Card, a small game, `lab-capture` before and after).

## Dependency freshness (2026-11-27)

- **done** Everything updated to the latest compatible versions and gated on the build server (`docs/UPDATE_AUDIT.md`). Blocked on upstream: ESLint 10 (react and jsx-a11y plugins) and TypeScript 7 (typescript-eslint). Re-run the audit regularly; Dependabot now watches cargo and npm.
- **rule** Builds, tests, clippy and front end checks run on the build server (`make ci` through the Remote_Build `generic-make` template, project slug `switch_sd_mgr`); the laptop only uploads source and runs real-card checks.

## Product integration (GUI, MCP, game manager)  [user priority, 2026-11-27]

Status today: CLI complete for every feature; GUI has none of the new features (no Games, installer, firmware installer, card or SD views; FirmwareView only checks and downloads); no MCP server (planned read-only wrapper only).

- **done** Parity and premium review against Sphaira and others: `docs/PARITY.md` (28 rows; Sphaira claims marked unverified where only search summaries were available: re-check against the repo, which moved to NaGaa95/sphaira).
- **next (P0 from the review)** Wire the NCZ reader into the install; persistent install queue with resume; search, sort and filter; SD free-space and 'what can I delete' advisor; orphan content finder (content without records, records without content, duplicate NCAs across storages, empty hash folders).
- **in progress** Title metadata: names, publishers, display versions, icons from the Control NCA (NAND, SD, packages): `core/titleinfo.rs`, `title-info`.
- **in progress** Multi-source library (shares, priorities) indexed by content meta, never by file name; update and DLC discovery and an install queue plan: `core/library.rs`, `library-scan`, `library-plan`.
- **in progress** One API layer for GUI, CLI and MCP (plan, build delta, apply via helper with confirmation, export), plus `switch-sd-mgr mcp` (stdio, read-only by default, `--allow-write` for mutations).
- **next** GUI: Games manager (icon grid and list, storage badges, update/DLC badges, detail panel, install/uninstall/export/update actions, queue with plan and delta review, card selector and health), Library view (sources, scan, actions), SD manager (space map per game, orphan content, balance advisor), emuMMC firmware updater view.
- **done** Move a title between NAND and SD: `move`, `move-repair` (core/mover.rs), proven by a replay of the console's Quest move (r5 -> r6), power cuts at every step and half-moved repairs. Open: GUI "Make room" flow (queue `Move` items, bulk uninstall with export first, `uninstall_finish` and the install space numbers exist in core: docs/API_SURFACE.md); the position of a non-front menu entry after a move is unconfirmed.
- **next** Firmware updater through the delta writer (today it uses the full-image copy flow); orphan and stale content cleanup; ticket manager.
- **later** Scheduled automatic update/DLC runs from several sources (dry run first, pins, per-title ignore); platform strategy for Windows/macOS card writing (delta export for manual apply, privileged helper).

## Installer pathways

- **done** Save writer (`save-edit`, core/savefs/edit.rs): create, delete, resize and patch files on any DISF save incl. version 0x50000, multi-block tables, one verified commit. Reproduces the console's Pokemon Quest update and DLC installs byte for byte in every touched save file; all 104 real saves pass the allocation-aware verify. Not yet shown to boot on the console.
- **in progress** Installer and uninstaller write path for the USER partition on image files (`install`, `uninstall`), proven on a rehearsal image against the console's own records.
- **in progress** Menu records finished: ns `/index`, application-view cache (`0041`), the application record byte at 0x72, the registered-time field.
- **done (read side)** SD-stored titles: seed and key derivation, NAX0 decrypt and byte-exact re-encrypt, SD content database read (228 of 228 SD records cross-checked on the main card's emuMMC), `sd-ls`, `installed-titles --sd`. Proven on real cards.
- **done** Console reference for an SD install captured (Big Pharma, lab round 5, docs/FORMATS.md): the exact SD files, SD database entry and NAND records an SD install produces.
- **done (software, scratch card)** Write to the SD side (`install --target sd`, `uninstall --sd-root`, `nsp-export --sd`): NAX0-wrapped NCAs with a fresh key per file, the SD content database (the save writer must create `/meta/imkvdb.arc` on a fresh card), ns record with storage id 5. Untested on hardware: needs the first real SD install.
- **done (reader)** XCI and XCZ/NSZ sources: `core/ncz.rs` streams NCZ (solid and block) back to the original NCA bytes and `package-verify` checks every NCA against its content id. Proven on a real NSZ (3.8 GB), XCZ (12.5 GB), XCI and 2 NSPs, ~13 MB/s limited by the network share (~190 MB/s CPU). No header-only shortcut exists; XCI needs no decompression.
- **done** `NczReader` plugged into the installer's NCA copy (NAND and SD), decoded sizes for space and the content database, XCI `secure` partition only, `compressed_supported` on in the planner and CLI. Proven: real NSP repacked as NSZ installs byte-identical content; real NSZ/XCZ/XCI plan cleanly; real XCI built as a delta on the rehearsal image (see docs/FORMATS.md).
- **done (planning)** Refusal rules in `install-plan` (core/installplan.rs): personalized tickets, unknown signature types, truncated or compressed packages, missing keys or content, system titles, already installed, not newer, no space, no ticket slot; warnings for a missing base game and old firmware. Dry run over the whole library: 327 of 530 installable (137 GB), 159 already registered, 44 refused (41 already installed, 1 damaged XCZ, 2 compressed, 3 not newer), none for tickets or keys.
- **later** Install queue: many packages in one pass, one heavy job at a time, resumable.
- **later** Rehearsal workflow: every install and uninstall runs on an image copy first and is verified before a card is touched.

## Discovery and inventory

- **done** Library (`library-scan`, `library-plan`, `docs/LIBRARY.md`): multi-source index by headers only (names never decide), update / DLC / install discovery against an emuMMC with an ordered queue. Real run: 530 packages in 64 s cold, 30 s warm; Quest yields exactly its 4 missing DLC.
- **next** Run the queue (batch installs with one delta per step), online version catalogue, library GUI.

- **done** `installed-titles` (NAND storage), `nsp-inspect`, `package-survey` (530 packages surveyed).
- **later** Library index: scan the share, match packages to installed titles, show what is missing or outdated, group base, update and DLC.
- **later** Compare an emuMMC with a package library (what to add, what is orphaned).

## Safe card writing

- **done (files)** Copy-on-write overlay and delta (`install/uninstall --delta-out`, `delta-info`, `delta-verify`, `tools/card/apply-delta.sh` with undo): proven on a 27 GB image and with fake-device gates; the block-device parts have never run on a real card.
- **done** First real-card apply (2026-11-27): Pokemon Quest base+update+Expedition Pack (NAND) and Big Pharma (SD) installed to TESTSD with `install --delta-out` + `apply-delta` (80 + 18 ranges, written and read back, undo files kept in `~/switch-sd-backups/deltas`); inventory and `nsp-export` verify from the card. Console boot and launch not yet tested.
- **was next** First real-card dry run: build a delta read-only against TESTSD, `delta-info` and `delta-verify` it, then apply with the sudo script and verify; keep the undo file.

## Hardware labs (when the console is free)

- **in progress** Uninstall labs on TESTSD (captures `scratch/sd-lab/u0`..`u4`): DLC, update, SD game and NAND base-only game done and replayed exactly (`uninstall_edits`, docs/FORMATS.md 'Uninstall semantics implemented'); cascade removal (DLC, update, base) is applied as that proven sequence and replayed against `u4`; pending: ticket removal, add-ons/updates on the SD, the byte 0x72 rule.
- **done (2026-11-27)** Console acceptance on TESTSD: installs by our tool (Quest base+update+DLC, Big Pharma, ASTRONEER base+update on SD) boot, launch and Move both ways on the real console; `move` (core/mover.rs) proven by replay and on the card (Stencil Art NAND to SD applied and verified). Open: a deliberately interrupted move to try `move-repair`; console test of uninstall-finish for an SD game; the FAT recovery/export success paths on real media.
- **later** First real installs of the offline installer on TESTSD, one pathway at a time.

## Product decisions (user, 2026-11-27, later)
- **No user-facing undo for uninstall.** Protection is instead: an "export to NSP first" option, a plain "You are about to delete <game name>, are you sure?" confirmation, and **bulk uninstall** (select many games, one confirmation listing them). The low-level delta undo file stays as a card-writer safety net, not a feature. The SD recovery folder is to be removed; SD files are deleted at a finish step after the console-side delta is applied (like move_finish).
- **Move needs no special undo.** "Move back" is the undo: moving between console storage and the memory card in either direction is the safe, symmetrical operation. The move journal / undo-move machinery is to be simplified to that.
- **Install/Add: space check before installing**, with a visual bar showing how much space is needed, free, and how far over if it does not fit (and which games to deselect). **Bulk install** is the normal path.
- **Clone to new SD** (idea): copy a whole card to one or several new cards for the same console: games on the card, emuMMC games and saves, system software, settings, full disk. Same console only for now (emuMMC and console keys are tied to the console). Plan/review/verify like every other write; never the main card as a destination without an explicit choice.

## Lab findings, 2026-11-27 (uninstall finish, NSP export, move-repair on SWITCHTEST)
- **Fixed:** export-first uninstall could never be confirmed: the plan names export folders after the game, the build's re-plan did not look names up, so the paths in the plan hash differed (`api.rs`, `uninstall_bulk_build` now plans with names when `export_first`). Needs a regression test with a fake inventory (the real-card run proved the fix).
- **Proven on the real card:** export-first uninstall (ASTRONEER, console storage, 2 NSPs verified by content id), SD uninstall finish step (Stencil Art: 1 database entry, 4 files; safe to run twice), `card-health` flags a move whose delta was never applied, `move-repair` finishes it (Big Pharma now on the card, card healthy).
- **Open, UX:** `move-repair` directions are named `forward`/`back`; for "record on console, copies on card" `forward` means "keep it on the console" and `back` means "finish moving to the card". Replace with plain choices ("Keep it on the console" / "Finish moving it to the card") in the CLI help, API and GUI; `card-health` cannot know which way the move was heading and should say so and offer both.
- **Open, docs:** an exported NSP has the same verified content (every NCA checked against its content id) but is not byte-identical to the library file (ticket/certificate container is normalised): say so in docs/FORMATS.md and the README.
- **Open, CLI parity:** the CLI `uninstall` is image-only; the SD/export-first/bulk flow exists in API, GUI and MCP but not as CLI commands (drove it through the MCP server in the lab).
- **Console check done (user, 2026-11-27):** ASTRONEER and Stencil Art are gone, Big Pharma is on the card and starts, Quest and Cafe ReMix still launch. Server `ci` green with the fix (413 tests).
