# Product design: the Switch SD Manager

> Kid friendly, mother approved. Rust only. Safe by default. Premium in every pixel.

This is the contract every part of the project builds against. If a feature, screen or message does not
meet it, it is not done.

## 1. North star

A person who has never heard of NAND, NCA, emuMMC or hekate can plug in a memory card, see their games with
real artwork, and add, update, remove or move games with one clear button each, knowing that nothing is
lost by accident: every change is explained first and checked after; moving a game can be reversed by moving it back, and
removing one asks first, can save a copy first and names every game it deletes. A power user gets the same engine
through the CLI and an MCP server, with every guarantee intact.

## 2. "Kid friendly, mother approved" rules (apply to every screen, message and command)

1. **Plain words.** No file names, hex ids, NCA/cnmt/emuMMC jargon in the default view. "Your game", "the
   update", "extra content", "memory card", "console storage". Technical details live behind a "Details"
   disclosure, never on the main path. Every term the app must use has one glossary entry and one tooltip.
2. **One obvious next step.** Each screen has one primary button, labelled with a verb the user would say
   ("Add games", "Update my games", "Make room"). Danger buttons are never primary and never the default focus.
3. **Say before, show after.** Before any change: a plain-language summary ("This adds 3 games using 4.2 GB of
   your memory card. Nothing else changes."). After: a result you can see ("3 games added. Your card is
   safe."). Installs, updates and tidy-ups end with an **Undo**; a move ends with **Move back**; a removal is final, so it
   ends with a plain list of what was removed and where the copy is (see "Decisions" below).
4. **Safe by default.** Dry run first, always. Defaults keep tickets, keep saves, never touch the main card,
   refuse anything unfamiliar. The destructive options exist but are named honestly and need a second,
   differently-worded confirmation that names every game ("You are about to delete [game name]. Are you sure?"), with the safe
   button focused.
5. **Errors that help.** Every error has three parts: what happened (one sentence a child can read), what is
   still safe ("Your games were not changed"), what to do next (a button). Never show a raw error or exit code
   first; keep the technical text under "Details" and in the log.
6. **Calm progress.** Long jobs show what is happening in words, a real progress bar, an honest time estimate,
   and "You can keep using the app" or "Please keep the card plugged in". Cancel is always safe and says so.
7. **Looks alive and friendly.** Real game artwork, large touch-friendly targets, readable type, good
   contrast, light and dark themes, no walls of text, no scary red unless something is truly dangerous.
8. **Accessible.** Keyboard complete, screen-reader labels, colour is never the only signal, text scales,
   reduced-motion respected. Language files from day one (English first, no hard-coded strings).
9. **Never a password.** The app never asks for, reads or stores a system password. Elevation is the
   operating system's own prompt, requested only for the final card-write step, with a plain explanation; on Linux the person
   can instead run one command once (`sudo switch-sd-mgr helper-install`, typed in their own terminal) so that step needs no
   prompt at all.
10. **Nothing surprising.** No hidden network calls, no telemetry, no background changes to a card. Automatic
    update runs only where the user switched it on, and still shows its plan first (or follows a saved
    policy the user approved, with a report afterwards). The one automatic network call is the start-up check
    for a newer version of the program itself: it is disclosed in Settings and the README, can be switched off
    (`update_check`), reads only the public release list, sends nothing about the card or the games, and never
    installs without a click.

## 3. Engineering principles

- **Rust only at runtime and for tooling that ships.** No Python, no shell scripts, no external tools
  (`lsblk`, `fsck`, `dd`, `losetup`) required to use any feature. The only non-Rust code is the web front end
  (TypeScript/React) and the platform build scripts. Developer-only checks may use Node already present for
  the front end.
- **One engine, three faces.** All behaviour lives in the Rust `core` crate behind one typed API
  (`core::api`). The GUI (Tauri commands), the CLI and the MCP server are thin adapters over it. A feature
  that exists in one face exists in all three, with the same JSON.
- **Plan, build, review, apply, finish, verify.** Every mutation is a pipeline: PLAN (read-only, refusals and
  warnings), BUILD (produces an artifact: a delta file, image copy or staged files, never touching the card),
  REVIEW (the summary and the touched-regions list), APPLY (the only step that writes the card's console-side
  data, via the platform's elevation, with identity and old-bytes checks and a low-level undo file), FINISH (the
  memory-card-side half of a move or of removing a game stored on the card, run only after the delta is applied;
  safe to repeat), VERIFY (read back and re-inventory). The delta's undo file is a safety net of the card writer,
  not a feature; the user-facing way back is "Move back" for a move and, for a removal, the protections below.
- **Content is identified by what it is, never by its file name.** Base, update, DLC, title id and version
  always come from the package's content meta. File names are display hints only.
- **Byte-exact or refuse.** Content is hash-checked against its content id before it is committed. Anything
  we cannot prove correct we refuse with a plain explanation.
- **Cross-platform by construction.** Linux, Windows and macOS are first class. Platform code lives behind
  one `platform` boundary (device enumeration, raw open/lock/flush, elevation, mount points); everything above
  it is identical. A feature that cannot work on a platform says so clearly and offers the safe fallback
  (build the change file, apply later or on another computer).
- **Tests are the product.** Real-data proofs (replays of console captures, round trips, byte comparisons)
  stay in the suite as ignored-by-default tests; unit tests need no private data; CI forbids Python and
  external tool dependencies in shipped paths.
- **Document every format and rule** in `docs/FORMATS.md`; every operation in the README command table and
  in the in-app Help.

## 4. Product map (what the user sees)

| Area | What it does | Plain-language promise |
| --- | --- | --- |
| **My Games** | Grid and list of installed games with artwork, name, version, size, where it lives (console storage or memory card), badges for update available / extra content / problem. Search, sort, filter, favourites. Detail panel with versions, extra content, what it uses, actions. | "Everything on this card, at a glance." |
| **Add games** | Wizard: choose where games come from (folder, share, files), see what is new, pick games, see the space needed, review, add. Handles base, updates and extra content in the right order. Supports plain and compressed packages. | "Pick games, we do the rest." |
| **Update my games** | Compares the card with your library (several sources, priorities) and proposes newer updates and missing extra content. One button applies the plan; saved policy for automatic runs. | "Keep everything up to date." |
| **Make room** | Space map per game; advisor ("these 3 games are big and not played lately"); finds leftovers (content nothing uses, empty folders, duplicates); move between console storage and card; remove with a copy saved first, a confirmation naming each game and bulk selection (no undo). | "Free up space without losing anything you love." |
| **Card health** | Is the card OK: file-system check, archive bits, folder structure, mismatched or missing content, free space, speed hint; one-click safe repair. | "Is my card healthy?" with a green tick or a clear fix. |
| **System software (firmware)** | The version on the card, the newest one allowed (capped by the newest Atmosphere and Hekate), one button. The route is found from the card: an emuMMC partition is updated offline, any other card gets the firmware folder for Daybreak. Proof, undo and the steps to finish on the console. | "Update the system the safe way." |
| **Homebrew** | What is on the card by its own files (never a manifest): what has an update, what can be added, and where updates come from. One button updates what is behind, through the same plan, apply, verify and undo as My SD. | "Keep my homebrew up to date." |
| **Backups** | One screen: a backup of your emuMMC (one file on this computer, tied to the card and the console), every backup with whether it was read back, putting one back (the app checks which card and console it came from first), and Saved copies (what the app kept before it changed your card's files, each with a quiet "Put it back"). | "Keep a copy of your emuMMC, safe on this computer." |

**Navigation (2026-12-01, owner direction).** There is no "Advanced" in this product, only features. The sidebar holds, in order: **My SD** (the home and the one-click "Make this card current"), **Homebrew**, **System software**, **Games** (one workspace with the tabs On your card, In your folders, Add games and Update my games), **Card care** (Make room, Card health, Backups and undo, Put my emuMMC back, Clone to a new SD (preview)), then **Settings** and **Help** at the bottom. Logs are the Activity section of Help. The older Dashboard, Updates, Apps, App Store, Sources, Config, Utilities and SSH screens are retired from the UI (their commands stay registered until the engine side is retired; `Todos.md` lists them). A Boot menu feature is planned between Homebrew and System software and has no entry yet.

**Update (2026-11-28).** The owner ran the real app and found the older tool screens poor. [DESIGN_SD_CARE.md](DESIGN_SD_CARE.md) designs one **My SD** screen that replaces
"Update my games" (as a screen), "System software" and the whole "Homebrew and tools" group, a **Game library** screen, and the engine commands behind them. Until it is built the rows above
describe today's screens.

## 4b. Decisions (user, 2026-11-27)

- **No user-facing undo for removing a game.** Protection is an optional "export to NSP first" (every file verified before
  anything is removed), a plain "You are about to delete [game name], are you sure?" confirmation, and **bulk
  removal** (select many games, one confirmation listing them). The low-level delta undo file stays as a card-writer
  safety net. There is no SD recovery folder: files on the memory card are deleted by a finish step after the delta
  is applied.
- **"Move back" is the undo of a move.** Moving between console storage and the memory card is symmetrical, so the
  same commands with the other destination put the game back. There is no undo-move machinery.
- **Add and update show a space check before anything is installed:** a bar with needed, free and how far over, and
  which games to deselect to make it fit. Bulk install is the normal path.
- **Clone to a new SD card** is designed, not built (section 9.2): copy a whole card (games, emuMMC games and saves, system
  software, settings) to one or several new cards for the same console, with plan, review and verify like every write. The
  main card is never a destination unless the person explicitly chooses it.
- **Automatic game updates** are designed, not built (section 9.1): they run only where the person switched them on, and either
  show the plan first or follow a policy the person approved, with a report afterwards.
- **Keys are found automatically** (`core/keyfile.rs`: the `SWITCH_SD_MGR_KEYS` variable, `keys/prod.keys`, the
  card, `~/.switch/prod.keys`); the user never types a path and no key value is ever shown or logged.

## 5. Architecture

```
React/Tauri GUI ─┐
CLI (clap)  ─────┼─> core::api (typed requests/responses, progress events, cancellation, operation lock)
MCP server  ─────┘        │
                          ├─ core::titles / titleinfo / library / installplan / uninstallplan / queue / cardhealth
                          ├─ core::installer / titleops / savefs / nand / ncmdb / overlay / sdstorage / ncz / nspfile / nspwrite
                          └─ platform::{devices, rawio, elevate, mounts}  (Linux, Windows, macOS implementations)
```

Platform layer responsibilities: enumerate removable disks and their partitions with labels, sizes and
roles (main card / test card / RCM loader / other) without external tools; open a block device read-only;
open a device for the single guarded write step (lock and dismount volumes where the OS requires it); flush
and verify; locate mount points; request elevation (polkit `pkexec` on Linux, UAC on Windows, an
administrator prompt on macOS) by re-executing this same binary in a narrow `elevated-apply` mode that
re-checks every gate itself (never trust the caller): USB/removable only, never the main card, identity and
old-bytes match, emuMMC partition window only, undo written and verified first, read-back verification.

Status (2026-11-30): that Rust writer is the emuMMC range writer. The command line (`delta-apply` / `delta-undo`), the GUI, the MCP server, the
queue and the `games` commands all call it through `core::api::apply_delta`, and on Linux it runs without a password after the
person ran `sudo switch-sd-mgr helper-install` once (`platform/helper.rs`: a root-owned copy of the program, a validated sudo rule
for exactly its `elevated-apply` entry point, and the read-only udev rule); without the helper, and on Windows and macOS, the
operating system's own prompt appears. It is tested with fake devices and read-only dry runs on Linux, and only compiled for
Windows and macOS. The Rust writer applied an ASTRONEER install delta on `SWITCHTEST` on 2026-11-28; an uninstall delta was
undone byte-for-byte, while undoing the older install after the console changed those bytes was correctly refused. The distinct
journaled card-file care writer was proven on real FAT on 2026-11-29 for add, replace, verify, exact undo and changed-byte refusal.
Large Atmosphere/Hekate updates, theme quarantine, a post-update console boot, and Windows/macOS writes remain unproven.

## 6. Quality bars

- Every user-facing string in a locale file; copy reviewed against section 2.
- Every operation has: a dry run, a progress model, cancellation, a way back or protection (see Decisions) and a test.
- Every error type maps to the three-part message.
- GUI: keyboard and screen-reader pass, light/dark, 1280x720 and small window, 1000+ games stays smooth
  (virtualized lists), icons cached.
- Performance targets: warm library scan of 500 packages under 2 s; inventory of a card under 3 s; no UI
  freeze (all work off the UI thread); memory bounded for 30 GB packages.
- Security: no shell-outs with user input, no arbitrary-path writes (allow-lists), elevation only for the
  card-write step, secrets never logged.

## 7. Milestones

Status on 2026-11-30. **Done** means built and tested; "proven on hardware" is said only where a lab on a real
console confirmed it.

1. **Foundation: done.** titleinfo (names, artwork), library, API and MCP server, parity review.
2. **Platform and card-write labs: core paths proven on SWITCHTEST.** Done: the Rust card layer (device enumeration, guarded raw write, elevation
   prompts, `delta-apply`, `delta-undo`, `device-hash`, `image-copy`, `image-verify`), the one-time passwordless helper
   (`helper-install`, `helper-uninstall`, `helper-status`), the apply path of the app, the MCP server and the queue on that
   writer, the removal of every shell and Python card tool (`tools/README.md` maps each to its Rust command) and the repository
   guard with no exception list; the Rust lab tools include file capture/diff and guarded real-card scenarios. The Rust range
   writer and card-file care writer have real-card proof recorded in `Todos.md`. Open: larger Atmosphere/Hekate writes and console
   boot, theme quarantine, Windows/macOS execution, and Rust FAT32 repair.
3. **Core P0: mostly done.** Done: compressed packages in the installer, the persistent resumable queue, card health
   with space map and advisor, the move (`move`, `move-repair`, finish journal), export-first and bulk removal, the
   install space check. Install, move both ways, `move-repair`, export-first removal and the memory-card removal finish
   are **proven on hardware**. The firmware updater on the delta writer is built and was proven on `SWITCHTEST` (2026-12-01: an emuMMC restore from a
   backup, then the offline system software install, then a boot to Home and a game). **Plug in and go** (one confirm for the card's
   files and the system software inside its emuMMC, in the right order, with one Undo for both, and a screen to put the emuMMC
   back from a backup) is built in the engine, the three faces and the app (`docs/DESIGN_SD_CARE.md` section 33); the combined
   confirm has not yet been run on a real card. Next: orphan and stale content cleanup actions, a ticket manager.
4. **Experience: in progress.** Done: the design system and component kit; My SD, game and card-care navigation groups; My Games,
   Add games, Update my games, Make room, Card health, Backups and undo and the Waiting list on the real commands; a first-run
   setup flow; a preliminary mock-browser audit and the first frontend cleanup. Open: one compact Games workspace with clear
   **On your card** and **In your folders** views, first-run/native audit, real artwork and supplied-share coverage, short FTP-first
   remote flow, older-screen localization, accessibility measurements and a full native click-through.
5. **Automation: next.** Scheduled update and extra-content runs from several sources with pins and reports. The building
   blocks exist (`library_plan` with pins, the queue); the "check automatically" switch on the update screen is stored
   but nothing runs on a schedule yet. Both features of this milestone are specified in section 9 (automatic updates, clone to a new SD card); neither is built.
6. **Release: later.** Signed builds for the three platforms, real-card certification on each OS, public docs.

## 8. Capability status

One row per capability, honest about how far each has been proven. The words:

- **designed** - a spec exists (this file), no code.
- **implemented** - code with unit tests on synthetic data.
- **replay-tested** - also checked byte for byte against real console captures (private data, ignored-by-default tests).
- **proven on hardware** - a lab on a real console and card confirmed it, with the date. Nothing else may be called proven.
- **compiled only** - builds for that platform in CI, never run there.
- **idea** - parked, no spec.

### 8.1 The product map (section 4)

| Capability | Status | What is and is not behind it |
| --- | --- | --- |
| My Games: list, artwork, versions, sizes, storage, badges, detail | implemented; read side proven on hardware (read-only on real cards) | `installed-titles`, `title-info` decode a real card's own records and metadata (NAND and SD side: 228 of 228 SD records cross-checked). The screens run on the real Tauri commands; no real-hardware click-through of every screen yet. |
| My Games: Game details panel with the parts of a game: the game, its update and **every extra on its own row** (number, name when known and where it came from, copyable title id, release, size, state), search, filter, sort, paging and select-many for 100+ extras; "Remove selected" / "Remove all extras" through the usual plan | implemented in the engine and the GUI (2026-11-28, owner feedback on the old "Extra pack" line); checked on the mock data (a game with 6 extras, one with 99) and by tests; **not yet clicked through on a real card** | `installed_titles.parts` and `title_names` on all three faces (`core/titlenames.rs`). The card stores no names for extras: they come from the optional public title list (Settings, off by default, `blawar/titledb`, one cached public file, nothing about the card or the person sent) or your library's file names, otherwise a stand-in "Extra 3 (…b003)". Whether the list names every DLC of the test card's games is **unverified**. Removing chosen extras reuses the proven partial-removal edit; steps not lab-verified stay held back as before. |
| My Games: archived games (the console keeps an entry, the files are gone): own state, name and picture from the console's cache, calm badge, "Archived (N)", Install again, Remove the leftover entry, bulk clean-up | implemented; read side checked on the test card (45 of 51 applications archived, 45 of 45 names and pictures read) | The cleanup removes only the ns record file and index entry (the proven whole-application step); never touches content, tickets or saves. Mock and unit tests; the removal has **not** been run on a console and the Home screen not checked afterwards. |
| Add games: install base, update, extra content to console storage or memory card | **Proven on hardware** (2026-11-27); Rust range writer separately proven (2026-11-28) | The original title suite used the former shell helper; a later ASTRONEER install delta was applied by the Rust writer on `SWITCHTEST`. The console launched that install. |
| Add games: compressed packages (NSZ, XCZ), XCI | implemented, replay-tested | A real NSP repacked as NSZ installs byte-identical on a rehearsal image; real NSZ/XCZ/XCI plan cleanly. Not yet installed from a compressed package to a console. |
| Add games: wizard, space check, queue | implemented | Persistent resumable queue (crash injected at every checkpoint in tests). The wizard and the space bar are GUI work on the real commands. |
| Update my games: find updates and missing extra content in several sources | implemented | `library-scan`, `library-plan` (priority, pins, only/exclude). A CLI scan and plan were measured on a 530-package network library; the current GUI has not been audited against the supplied share, and source-path completeness still needs comparison with the 541-path exact scan. |
| Update my games: apply the plan | implemented (it is the queue and installs) | Installs are proven; the one-button run on a real card has not been clicked through. |
| Update my games: saved policy, automatic runs, report | **designed** (9.1) | Building blocks exist; the "check automatically" switch is stored but nothing runs. |
| Make room: space map, advisor | implemented | `card-health`, GUI Make room. |
| Make room: move between console storage and memory card, and Move back | **proven on hardware** (2026-11-27) | Games installed by this tool moved both ways on the console. |
| Make room: `move-repair` of a half-done move | **proven on hardware** (2026-11-27) | |
| Make room: remove with export first, then the memory-card finish step | **proven on hardware** (2026-11-27) | ASTRONEER export-first removal, Stencil Art memory-card finish. |
| Make room: removing only an update or extra content stored on the memory card; ticket removal; menu position after a move | implemented, replay-tested | Not confirmed on a console. |
| Make room: bulk removal (GUI, confirmation naming every game) | implemented | Not clicked through on hardware. |
| Card health: content checks (missing, damaged, leftover files, copies on both storages, half-done moves, free space) | implemented | Reads only. |
| Card health: safe clean-ups (archive bits, empty folders) as a delta | implemented | Same writer as everything else. |
| Card health: FAT32 file-system check and repair | **idea** | The former script ran external `fsck.fat`; the product has no Rust FAT check or repair (open question 10.7). |
| System software: installed version, catalog comparison, verified download | implemented | CLI `firmware ...`, `nand-info`; GUI status and a read-only plan. |
| System software: offline install into an emuMMC (image files) | **proven on hardware on an image copy** (booted to Home, a game launched) | `firmware-install` writes a regular image file: new NCAs, the rebuilt content database save, BCPKG2 and package1 in BOOT0/BOOT1 (docs/TOOLKIT_ROADMAP.md stages 1 to 5). |
| System software: install into a card's emuMMC through the delta writer (`emummc_firmware`, `games emummc-firmware`, `cmd_emummc_firmware`; `core/emmcfw.rs`) | **built (2026-12-01); not yet run against a real card or an image copy** | The proven `firmware-install` writes (`fwinstall::apply_on`) run on a copy-on-write overlay over the card (opened read-only; the overlay window is BOOT0, 8 MiB before the GPP, to the end of the GPP), the changed pages become a delta file, and the one card writer applies it (label and identity checks, old bytes, an undo file first, read-back); the result is read back (every range, the installed version, the four boot packages). The boot image packages the emuMMC uses are DISCOVERED by byte equality (never a hardware name asked) and refused when not proven. Needs the console keys. Owner lab: docs/TESTING.md. |
| Restore a card's emuMMC from a backup image (`emummc_restore`, `games emummc-restore`, `cmd_emummc_restore`; `core/emmcrestore.rs`) | **built (2026-12-01); proven on generated image files in CI and on a 31 GB copy of the real 21.2.0 backup (23.5.0 and back, exact undo; docs/DESIGN_SD_CARE.md section 30); not yet run on a card** | Compares the card's emuMMC partition with the image byte for byte (read-only), writes only the differing areas as a delta through the one card writer (identity and old-bytes checks, undo file first, read-back), then reads every area back and compares it with the image. Needs no keys; refuses the main card, a size mismatch, a bad `.sha256` and a file-based emuMMC. The undo file puts the card back exactly. |
| System software: one command for the Daybreak route (`firmware_place`, `games firmware-place [--force] [--plan-only]`, `cmd_firmware_place`) | built and gated on generated cards (2026-12-01); the plain placement is proven on `SWITCHTEST` (2026-11-30/12-01) | Finds the version, downloads and proves it, plans, builds, applies through the journaled writer, verifies. A `firmware/` folder that holds anything is refused in three parts unless approved (`--force`, `overwrite`, the app's confirm), then every file is saved first and Undo restores it exactly. |
| System software inside "Make this card current" (route by discovery) | **built in the engine (2026-12-01); not yet run on a card** | A card with an emuMMC partition takes the offline emuMMC route (`care_plan` step `emummc_update`, prepared by `care_build`, applied by `care_apply` after the card's files, each step individually undoable); a card without takes the `firmware/` folder route. The My SD row says which, in plain words (docs/DESIGN_SD_CARE.md section 29). |
| Homebrew and tools (catalog, update, overlay check, sysmodule audit, SD preflight, backups) | implemented (the original updater) | Backups exclude `Nintendo/` and emuMMC data by design; they are not a whole-card backup. |
| Plug in and go: one confirm for the card's files, the start-up files and the system software inside the card's emuMMC (`care_plan` -> `care_build` -> `care_apply`; GUI "Update all" on My SD and the System software button; the same plan on the command line and in the MCP server) | **built (2026-12-02); the engine order, the failure handling and the combined undo are unit tested with the card writer replaced; not yet run on a real card** | One review (steps in the apply order, the emuMMC last, what happens if it stops), one confirm; the card's files first, the emuMMC last (so a card whose Atmosphere must be updated first never gets the new system software without it); one Undo that puts the emuMMC back first and then the files (refusing everything, and changing nothing, when the emuMMC cannot be put back); a stop after the files went on is said in three parts and planned again, never repeated; the console key file is looked for before anything is downloaded. Details, and what is proven where: docs/DESIGN_SD_CARE.md section 33. |
| Backups (GUI over `emummc_backups`, `emummc_backup_plan`, `emummc_backup`, `emummc_backup_verify`, `emummc_backup_record` and `emummc_restore`) | **built (2026-12-02), screen and engine; proven on generated images in CI and read-only on SWITCHTEST; the screen has been run only against the mock engine** | A backup only reads the card and is written on this computer (copied, hashed, read back, recorded; a stop deletes it; 15 GiB always stays free). The repository shows each backup's card, console, kind, size and whether it was read back. A restore compares the record with the card (match, another card, another console, unknown) and asks for the card's name and one more tick unless it is a match; a card with no emuMMC, another size or another kind is refused in three parts. The comparison is read-only, the writing is in four stages, the old bytes are kept first (Saved copies). `docs/DESIGN_SD_CARE.md` section 38. |
| Saved copies (the old "Backups and undo"): delta undo files, list, put back | implemented | Undo files exist and were written by the former helper; a restore through the Rust `delta-undo` is not yet proven on a card. |
| Clone to a new SD card: the read-only plan (`clone-plan`: categories with sizes, three layouts, fit and over-by, what to leave out) | implemented | Unit-tested on fake cards (folders and sparse disk images). Reads a card by label, a folder or an image; the real-card read-only check is an ignored test the owner runs (`CLONE_SOURCE_LABEL`); not yet run on a real card. Writes nothing anywhere. |
| Clone to a new SD card: the screen over the plan (tiles, layouts, live space bar, Clone greyed out unless `executable`) | implemented (plan only) | Pressing Clone only shows what the writing step will do; it calls nothing that writes. Tested on the mock engine; not looked at on a real card. |
| Clone to a new SD card: capture, write and verify | **designed** (9.2) | Not built; needs its own approval. |
| My SD: selected-card status and file care | **Implemented; selected file writes proven in focused real-card labs** | Phase 3 add/replace/verify/undo is proven on `SWITCHTEST`; the broad Atmosphere/Hekate update, theme quarantine and console boot are still open. Update-all and blank-card setup remain designed. Browser UX pass used mocks; native UI has not had a full click-through. |
| Card facts read from the files: every attached card classified by what is on it; Atmosphere version and supported system software from the `package3` header, Hekate version from the payload block; themes, signature patches, the firmware folder, the card's install records | implemented (engine, read-only; no screen yet) | `care_cards` and `care_status` (MCP, `games care-cards`, `games care-status`, `cmd_care_cards`, `cmd_care_status`): unit tests on synthetic byte fixtures, the real header bytes (read from the real `SWITCHTEST`, `SWITCH SD` and a file copy of a card, read only) and CLI contract tests; the live read of the real cards is the ignored test `real_card_versions` (versions only), not yet run by the owner (docs/FORMATS.md "Reading the card"). The main card is listed look-only through the one write switch `core/guard.rs`. The older screens still read Hekate from a file name until Phase 2. |
| System software computed by the engine for the selected card (newest official from the NinUpdates feed, supported maximum from the Atmosphere and Hekate releases, the plain verdict, the firmware source's catalogue) | implemented (the verdict, read-only); the verified download and the write into the card's `firmware/` folder are **designed** (Phase 6) | `care_status` and `firmware_latest`; no version list anywhere; offline uses the last cached answer and says so. The web view's hard-coded list and the workspace download are still there until the screens are replaced; the owner chose `THZoria/NX_Firmware` as the source, key files are never listed or downloaded. |
| Real public catalogue (Homebrew App Store CDN, 518 packages checked 2026-11-28) beside the reviewed built-in list; installs tracked by origin in a record on the card; real icons or neutral monograms, no emoji | **reader built (Phase 2: `catalog_list`, the apps group, `icon_get`)**; the card's record writer is built (Phase 3: `installed.json` is written by the care apply, tested on temporary folders); installs from the store by origin, the browse drawer and libget's records are designed (Phase 4) | Licences shown per app; conditional requests; nothing repackaged. |
| Game library and installed games | **Implemented as separate destinations; merge direction accepted** | Keep one compact Games workspace with **On your card** and **In your folders** views, grouped base/update/extra content, clear missing-update/DLC states and contextual actions. Do not turn it into a long scroll. The CLI library scan has a prior 530-package network result; the current GUI/share path and all cover rows still need review against the exact 541-path source baseline. |
| Purposeful loading states per area (structure-matching skeletons, words, counts) that respect reduced motion | **implemented**: one slim strip with the stage in words and only real counts, results shown as they are known (My Games reads in stages), scenes only where they carry information (docs/UX.md 8.8) | Replaces the single grey `.skeleton` block. |
| RCM payload launcher from the computer (own small implementation, Linux first); remote Switch over FTP (and an OS-mounted MTP folder) | **designed** (feasibility assessed) | The GPL-2.0 `tegra-rcm` crate cannot be linked into this MIT program; Windows needs a libusbK driver, so it stays guide-only until a lab. No code. |
| First-run setup: live steps for the card, keys, folders and sources; skips satisfied steps; re-runnable from Settings | Implemented; UX audit open | The browser mock intentionally does not show setup. Native first-run has not been walked through, and a request for console keys must stay brief, optional and private. |
| Keys found by themselves: the keys folder, the card in use, every plugged-in card (read in place), `~/.switch`; counts only | implemented | Unit-tested with fake keys. `title.keys` is counted when present (this app does not use it); no other file that key dumpers write is looked for, because none is verified in docs/FORMATS.md. |
| Starter sources work in a development run, a portable package and an installed app | implemented | The reviewed `sources.defaults.json` is compiled in as the fallback; a failure shows in the dialog in three parts. |

### 8.2 The card writer and the faces

| Capability | Status | What is and is not behind it |
| --- | --- | --- |
| Copy-on-write overlay and delta build (`install`, `uninstall`, `move` with `--delta-out`) | **proven on hardware** (2026-11-27) | The card is only read; deltas of 80 and 18 ranges were applied to the test card. |
| `delta-info`, `delta-verify` | **proven on hardware** (read-only on the real test card) | |
| `delta-apply` / `delta-undo` (Rust range writer: every gate, undo first, read-back) | **Proven on SWITCHTEST (2026-11-28)** | ASTRONEER install delta applied; uninstall delta applied and undone byte-for-byte. Undo after the console changed the install bytes was refused. Windows/macOS remain compiled only. |
| Journaled `care-apply` / `care-undo` (card-file writer) | **Proven on SWITCHTEST (2026-11-29)** | Add and replace an existing file, verify, exact undo, refusal when the recorded bytes changed; 404-file hash/tree comparison. Large update performance and console boot remain open. |
| Elevation: passwordless helper (`helper-install`, `helper-uninstall`, `helper-status`) | **Linux helper proven on the user's system (2026-11-28)** | The helper installed and reported ready before the real Rust writer lab. The sudoers drop-in is validated before activation. |
| Elevation: operating-system prompt (polkit `pkexec`) | implemented | Method choice and quoting are unit-tested; a real prompt has not been exercised. |
| Elevation: Windows UAC, macOS administrator dialog | **compiled only** | Never run. |
| Device enumeration without `lsblk` (Linux sysfs and udev, macOS `diskutil`, Windows Win32) | implemented; Linux proven on real cards (read-only) | macOS and Windows are compiled only. |
| Read-only card access for a normal user (udev ACL rule, installed by `helper-install`) | proven on hardware with the hand-installed rule of the labs; the generated rule is new | |
| `device-hash`, `image-copy`, `image-verify` | implemented | `device-hash` replaced a proven tool; the image tools are new. |
| `apply_delta` through the API for the GUI, MCP and queue | implemented | Calls the Rust writer through a `CardWriter` (tests use a fake that never touches a card). |
| MCP server (read-only and, with `--allow-write`, plan-confirmed writes) | implemented | One tool per capability with the same JSON as the app and the `games` commands. |
| `games` command group generated from the MCP tool list | implemented | Cannot drift from the tool list (a test). |
| Self-update from GitHub releases | implemented | Not exercised against a real release. |
| CLI help that tells the truth (every command has a one-line description and an example; tests fail on a missing command, flag or file) | implemented | `clihelp.rs` and the help tests in `main.rs`. |
| Three-part errors on every face | implemented | The older text-only commands classify their errors by kind (`plain_from_message`); the engine errors map by code. |
| Rust lab tools (`lab-files-capture`, `lab-files-diff`, fixtures, `lab-run`) | implemented | Real-card write scenarios require explicit `--yes`; they were not exercised in this UX/build checkpoint. |
| Save writer (`save-edit`), NCZ reader, SD-side encryption, content database writers | replay-tested; **proven on hardware** through the installs and moves that use them | |
| Windows and macOS GUI and card layers | **compiled only** | |
| Ticket manager, orphan-content cleanup actions | **designed** (next) | `card-health` reports orphans; no action removes them yet. |
| Signed builds, real-card certification on each OS | **idea** | |
| Accessibility and localization pass (English only today) | open | |

## 9. Designs for the two unbuilt features

Both are specified to the level a builder can start from. The first does not exist in code; of the second only the read-only plan (`clone-plan`) is built; section 8 says so. Both follow the contract:
plain words, one obvious next step, say before and show after, safe by default, three-part errors, never a password.

### 9.1 Automatic game updates and extra content

**Goal.** Keep the games on one or several cards up to date with the newest updates and extra content found in the person's own
package sources, without the person having to remember to do it. It runs **only where the person switched it on**. It either
shows its plan first, or follows a policy the person approved, and tells them afterwards what it did.

**User flow, in plain words.**

1. In "Update my games" the person adds one or more *sources* (a folder, a network share) and puts them in order. That already
   exists (`library.json`, `library_plan`). The newest usable update wins; when the same version is in two sources the first
   source wins; a damaged package never beats a usable one.
2. They press **Check now** and read the plan: "3 updates and 2 extra contents for 4 games, 5.1 GB, it fits. 1 game skipped:
   the package is damaged." One button, **Update my games**, runs it (build, apply, finish for each step, one job at a time,
   with the usual progress and Cancel).
3. Optional: the switch **Keep my games up to date** for a card. Turning it on opens a short screen that says, in words, what
   will happen on its own: which card, which sources, "updates and extra content for games already on the card; never new
   games, never removals, never downgrades", how much it may use, and when it runs ("when this app is open and the card is
   plugged in"). The person chooses **Show me the plan first** or **Do it for me and tell me afterwards**, may pin games ("stay on
   this version" or "never touch this game"), and approves with one button after seeing a sample run on the card as it is now.
4. After every run there is a **report**, in plain words: what was updated (game, old version to new), what extra content was
   added, what was skipped and why, what failed and what is still safe, how much space was used, and a button **Put it back**
   for the last run. Reports are kept and listed under "Backups and undo".

**Data and state.**

- `update-policy.json` (user config folder, next to `library.json`): `{ version, cards: [{ label, disk_signature, enabled,
  approved_at, approved_rules_hash }], sources: [library source labels in order], rules: { include_extra_content,
  include_new_games: false, allow_downgrade: false, require_fit: true, keep_free_bytes, max_bytes_per_run, storage:
  "same_as_base" }, pins: [{ title_id, version | "never" }], mode: "show_plan_first" | "follow_policy", when: "manual" |
  "card_attached" }`. A card is identified by label **and** disk signature, so a different card with the same label is not
  covered.
- Reuses `library.json`, `library-index.json`, the work queue (`queue.json`) and the finish journal. New: run reports under
  `~/switch-sd-backups/reports/update-<time>.json` (what was planned, what ran, per step the delta file, the undo file and the
  result).
- The policy stores **rules**, not plans. Each run plans again against the card as it is now.

**Safety gates.**

- The pipeline is the usual one (plan, build, apply, finish, verify) with the same gates; a policy cannot widen them. The card
  writer's own checks still apply: it refuses when the card changed since the delta was built, so a card that was used on the
  console between planning and applying stops the run with "nothing was written".
- **Follow the policy only when the plan is inside it.** Anything outside the rules stops the run at "needs your review" and shows
  the plan: a new game, a downgrade, a removal, a source not on the list, a pinned game with a newer version, a plan bigger than
  `max_bytes_per_run`, less free space than `keep_free_bytes`, any refusal of `install-plan` (personalized ticket, damaged or
  unknown package, missing keys), or a card that is not the approved one.
- The first runs after approval are **dry runs by default** ("this is what would have happened"), until the person has seen
  two reports.
- Never touches a card the person did not switch on; the switch and the card it covers are visible in the app header ("Auto
  update is on for SWITCHTEST"). The unprivileged side never writes; only the apply step does, through the card writer.
- No network fetching of games: sources are the person's own folders and shares. (Homebrew catalog updates are a separate,
  existing feature.)
- Unattended apply only where the passwordless route exists (Linux with the helper). Where a prompt would be needed (Windows,
  macOS, Linux without the helper) a run prepares everything and stops at **ready to apply**, with a notification, and the person
  presses one button.

**Failure and undo.**

- A failed build or a refusal writes nothing and is reported with what is still safe. Interrupted runs resume from the queue (it
  survives power cuts at every checkpoint in tests) and are safe to run again.
- Each applied step has its undo file. "Put it back" applies the last run's undo files in reverse order; it works only while the
  card is exactly as the run left it (the writer checks), and says so plainly otherwise. A run that fails verification stops and
  offers the undo of that step.
- Extra content and updates that were skipped are never retried silently with other rules; the report names them.

**Faces.**

- CLI and MCP (the `games` group is generated from the MCP tools): `update_policy_get`, `update_policy_set` (changes only the
  policy file), `update_run` (`dry_run`, or `apply` with `confirmed` and the plan hash for `show_plan_first`; with a policy
  `follow_policy` it needs `policy_hash`), `update_report_list`, `update_report_get`, `update_undo_last`. Example:
  `switch-sd-mgr games update-run --image card:SWITCHTEST --dry-run`.
- GUI: "Update my games" gets the sources list (drag to reorder), **Check now**, the **Keep my games up to date** switch with
  its approval screen, pins on the game detail panel, the report list and **Put it back**. Tauri commands `cmd_update_policy_get`,
  `cmd_update_policy_set`, `cmd_update_run`, `cmd_update_reports`, `cmd_update_undo_last`.
- Scheduling in version 1 is "while the app is open": a timer plus the card-attached event. An operating-system scheduler
  (systemd user timer, Task Scheduler, launchd) running `switch-sd-mgr games update-run --policy` is version 2.

**Open questions** (also in section 10): the policy approval wording; what "the same version in two sources" means when the
file names disagree (content meta decides, never the name); how long reports are kept; whether a pin should also block extra
content of that game; whether `follow_policy` may ever run without the app open (only with the Linux helper).

### 9.2 Clone to a new SD card

**Goal.** Make one or several new memory cards that behave like the person's card for **the same console**: the games on the
memory card, the emuMMC with its games and saves, the system software, and the settings. Never touches the source card, never
writes the main card as a destination unless the person explicitly chooses that.

**Status.** The **plan** is built and read-only: `clone-plan` (command line `clone-plan` and `games clone-plan`, MCP tool
`clone_plan`, Tauri command `cmd_games_clone_plan`, one JSON, see `docs/API_SURFACE.md`). Capturing, writing and verifying a card
are designed below and **not built**; they need their own approval. Nothing in the plan writes to a card or device.

#### The plan (built)

The owner's screen: **category tiles with sizes**, tick or untick each, pick a destination layout, and see at once whether it
fits. The Clone button is **greyed out whenever `executable` is false**, and when the reason is space the screen shows an
unmissable over-space signal built from `fit.over_by_bytes` ("Too much space needed: over by 4.3 GB") together with the
`deselect_to_fit` list (the smallest thing to leave out, or the biggest ones until it fits).

*Source.* `card:LABEL` (read only; the main card `SWITCH SD` may be the source), a mounted **folder** (the FAT32 side only: the
size of a partition-based emuMMC is not visible from a folder) or a **disk image file** (an MBR with a FAT32 partition and, if any,
an emuMMC partition of type 0xE0; a bare FAT32 image works too). The walk streams the directory tree once, takes sizes from
directory entries (no hashing), keeps bounded memory (folders near the top, game content files, a short oversize list) and reports
progress and honours cancellation every few hundred entries. Content is told apart by what it is: folder roles, and for games the
content ids and application ids from the console's own records, never file names alone.

*Categories* (ids are stable; each has bytes, a count, a plain label and one-line explanation, `selectable`,
`selected_by_default`, `requires`, `carried_by` layouts, `items` for the screen to expand and `details`):

| Id | Plain label | What it holds | Unselect? | Default | Needs |
| --- | --- | --- | --- | --- | --- |
| `homebrew_system` | Homebrew and system files | `atmosphere/` (without config and hosts), `bootloader/` (without its ini files), `switch/` apps and overlays, sysmodules and mods in `atmosphere/contents`, `sept/`, `firmware/`, payloads and the boot files in the root | no (the card does not start without it) | kept | |
| `settings` | Settings and configs | `atmosphere/config`, `atmosphere/hosts`, the ini files of `bootloader/` and `bootloader/ini`, `config/`, ini files in the root | yes | kept | |
| `emummc` | The emuMMC | the partition (0xE0) or the `emuMMC/<name>` folder files of the active emuMMC: `bytes` is the raw size. Inside, with the console keys: system software version, the games on console storage with sizes, the save files (count and size; which game each belongs to is not decoded) | yes (layout A and B carry it; C does not) | kept | |
| `games_on_card` | Games on the memory card | the active emuMMC's `Nintendo` folder (content, SD saves) without its Album; per game name and size when the keys allow | yes, per game too | kept | `emummc` (when the card has one) |
| `saves_backups` | Saves and backups | `JKSV/`, `switch/Checkpoint/saves` and `extdata`, `switch/EdiZon/saves`, `Checkpoint/`, `EdiZon/`, and Hekate's `backup/` (which can hold the console's own NAND backups) | yes | kept | |
| `captures` | Screenshots and videos | the Album | yes | kept | |
| `sysnand_sd_content` | Files of the console's own storage | the root `Nintendo` folder when the emuMMC uses another one | yes | **not kept** (works only with that console's original storage) | |
| `other` | Everything else | user files, ROMs, RetroArch, any folder not recognised, other emuMMC folders; the biggest folders are listed | yes | kept | |

Folders can be left out one by one (`skip_folder`), games on the memory card one by one (`skip_game`, needs the keys). Games
**inside** the emuMMC cannot be left out singly: they live in its own storage, which is copied as a whole.

*Layouts* (all planned, none written). The first 16 MiB of the card are the partition table and alignment.

| Layout | What is written | Carries | Does not carry |
| --- | --- | --- | --- |
| **A** `partition` | MBR, a FAT32 data partition, then an emuMMC partition (0xE0) of the source's emuMMC size rounded up to 16 MiB; `emummc.ini` points at it (its sector is rewritten) | everything selected, the emuMMC byte for byte | the console's internal storage, what is left out |
| **B** `file` | One FAT32 partition. The emuMMC is files: `emuMMC/<name>/boot0`, `boot1`, the marker `file_based` and the NAND in `emuMMC/<name>/eMMC/00`, `01`, ... in parts below the FAT32 file limit; `emummc.ini` has `sector=0x0` | everything selected, the emuMMC as files | same |
| **C** `files-only` | One FAT32 partition, no emuMMC | settings, homebrew, saves, captures, your own files | the emuMMC and, when the source has one, the games on the memory card |

Layout C says in plain words that **games' registration lives in the console's storage or the emuMMC, so game files on this card
alone will not show up on a different console or on one whose storage was reset**; it is for the card's files, not for moving games.
Entries in Hekate and Atmosphere that start the emuMMC will not find one on a card made with C.

*Fit.* For each layout and a destination (a card by label, an image file, or `to_size` bytes) the plan computes
`needed_bytes`, `free_bytes`, `over_by_bytes`, `fits` and a plain `reason`, with a breakdown: the data takes whole clusters per
file plus the clusters of the folders (the cluster size is a parameter, 4 to 64 KiB, default 64 as the former preparation script
used); the volume loses two FAT tables and a reserved area; 16 MiB go to the partition table; a reserve of a few percent of the
card stays free (`margin_percent`, default 3); the emuMMC partition of layout A takes the source's size. A card smaller than the
emuMMC partition plus the files is impossible for A and says so. A file over 4 GB cannot exist on FAT32: a game content file is
split in chunks as the console does, anything else is **refused with its path** (leave its folder out or split it first). A
card over 2 TB is used up to the partition table's 2 TB limit.

*Selection and dependencies.* `keep` names categories (omitted: the defaults, filtered by the layout); `requires` is enforced:
games on the memory card need the emuMMC, so layout C refuses them with a reason and layouts A and B refuse a selection that
leaves the emuMMC out. The result is `executable` only when a layout and a destination are chosen, nothing is refused and it fits.
`plan_hash` covers the source (its sizes), the selection, the layout and the destination and will be the `confirm` of the build step.

*Safety.* Read only everywhere (the FAT library is wrapped so that no write can go through it). A destination is a card by
label, an image file or a number, never a device node; only USB or removable cards are listed, so an internal disk cannot be
named; the **main card is refused as a destination, whatever its letter case, with the wording of this section** ("never offered as
a clone destination ... Advanced step ... verified saved copy"); the source and the destination must be different cards (same
label, same device, a destination image inside the source folder). The Advanced choice is not part of the plan. No key value is
ever read into the result.

#### Capture, write and verify (designed, not built)

**What is copied.** Three parts, because that is how a card is made (the layout of a hekate-made card, which the former preparation script
reproduced: an MBR with a FAT32 partition, 64 KiB clusters, and an emuMMC partition of type `0xe0` aligned to 16 MiB):

1. The files of the FAT32 partition: Atmosphere, hekate, homebrew, settings, the `Nintendo` folder (games and saves stored on the
   memory card), the `firmware` folder. File by file, each hashed.
2. The emuMMC partition, raw: it holds the emuMMC games, their saves, the system software and the console's own settings. Byte
   for byte, hashed as a whole.
3. The partition layout and the `emummc.ini` entry that points at the emuMMC partition (its sector is rewritten for the new
   card). The console's own internal storage (sysNAND) is never copied.

**Same console only**, because the memory-card content is encrypted with a key derived from the console's own seed and the
emuMMC carries the console's identity. The product does not try to make a clone for another console, says so on the first
screen, and records a fingerprint of the console identity (a hash, never the key) in the clone package so a mismatch is visible.

**User flow, in plain words.** Two steps, so the card can be copied to many cards later:

1. **Save my card** (read-only on the source): plug in the card, choose **Clone my card**, press **Save a copy**. The app reads
   the card (it asks to be unmounted or read-only so nothing changes while it reads), writes a *clone package* to a folder
   (`card.manifest.json`, `files/`, `emummc.img` kept sparse) and checks it by hashing everything it wrote. The result: "Your
   card is saved: 21 GB, checked." This package is also a real whole-card backup, which the existing backup is not (it excludes
   `Nintendo` and emuMMC data).
2. **Write to a new card**: choose the package, plug in one or several new cards, and the app shows only cards it may write.
   For each: model, size, what is on it now ("This card holds 3 partitions and 41 GB of files. Everything on it will be
   erased."). The review says what will be written and how long it takes. The person types the card's size to confirm (not a
   word the app already shows). Then each card is partitioned, formatted, filled, **verified** (every file and the emuMMC hash
   read back through a fresh reader) and only then made bootable (the files that start hekate and the `emummc.ini` entry are
   written **last**, so an interrupted clone never starts half-copied). The result per card: "Card 2: ready, checked. Put it in
   your console and start it as usual."

   With the plan above the first screen of this flow becomes: choose the source, see the category tiles, choose the layout and the
   destination, and only then **Save a copy** / **Write**; the written card follows the chosen layout and selection, and the
   build step takes the plan's `plan_hash` as `confirm`. **Games left out** of a clone whose emuMMC is carried stay registered in
   the copy's console storage: the build step must unregister them in the copy (the uninstall machinery run on the new card), or
   they appear in the home menu without their data.

**Data and state.**

- The clone package: `card.manifest.json` (format version, source card model and size, partition layout, every file with path,
  size and SHA-256, the emuMMC hash, the console fingerprint, the program version) plus the data. Owner-only.
- A job journal per write (`~/switch-sd-backups/clones/<id>/job.json`): the destination's identity (disk signature and size
  recorded at review time), the step reached, so an interruption resumes or restarts cleanly.
- The destination is addressed by the identity recorded at review. If the card was swapped between review and write the write
  refuses.

**Safety gates.**

- Destination: USB or removable only; **never a disk that holds the main card's label** (matched whatever its letter case);
  never an internal drive; never the source card; size at least what the layout needs; identity (disk signature, size, model)
  unchanged since the review; all of its partitions unmounted. The typed size confirmation is required for every card.
- **The main card as a destination** is refused by default and does not appear in the list. It can be chosen only in an
  "Advanced" step that says what that means, with a different confirmation (type the card's label and size), and only if a
  verified clone package of that card made in the same session exists. (Open question 10.1 covers how end users, whose own card
  is the card to change, are served by the same refusal.)
- The source is only read. Reads are repeated through a second reader and hashed (`device-hash --consistency` style) so an
  unstable reader or a half-seated card is a refusal, not a bad copy.
- **Whole-disk writes are a different, wider operation than the delta writer** (which may touch only the emuMMC window of a card
  it recognises). They get their own elevated entry point with its own gates and **are never passwordless**: even with the
  Linux helper installed, a clone asks through the operating system prompt every time. That is a deliberate choice (open
  question 10.3).
- Nothing is formatted or partitioned until every earlier gate has passed; after the layout is written, every later step is
  verified before the next starts.

**Failure and undo.**

- The source never changes, so there is nothing to undo there.
- A destination card is erased by design, so the way back is the saved package and a rerun. A failure leaves the card visibly
  unfinished (no boot files), says which step it reached and what is still safe ("your original card was not touched"), and
  offers **Try again** (resumes when the identity and package match) or **Start over**.
- Several cards: each is its own job; one failing does not stop or change the others; the report lists each card's result and
  hash.

**Faces.**

- CLI and MCP: `clone_plan` (**built**: source, selection, layout, destination; returns the `plan_hash`), and designed:
  `clone_capture` (read-only build of the package), `clone_write` (`confirm` = `plan_hash`, `confirmed_size` for each card),
  `clone_verify` (re-check a card against a package, read-only). Example of the built step: `switch-sd-mgr clone-plan --source
  card:SWITCHTEST --to-size 128000000000 --layout A`.
- GUI: a "Clone my card" wizard: choose the card, category tiles and layout (from `cmd_games_clone_plan`), **Save a copy** with
  progress, choose new cards (the main card hidden), review, typed confirmation, per-card progress, per-card result. Designed
  commands: `cmd_clone_capture`, `cmd_clone_write`, `cmd_clone_verify`.
- Platform: partitioning and formatting in Rust (the FAT library formats FAT32; the MBR is written by hand), on Linux, Windows
  (volume locking) and macOS (`diskutil` unmount); each platform is proven separately before it is offered.

**Open questions** (also in section 10): answered by the plan: the smallest destination that is safe (`fit.minimum_needed_bytes`:
the required files plus the emuMMC partition, the 16 MiB head, the FAT tables and the reserve), and the 4 GB file limit. Still
open: cards over 256 GB (the plan sizes FAT32 volumes up to the 2 TB partition table limit; a clone onto such a card is
unproven), whether a clone may keep the source card's label and volume id (two cards with the same label in one computer break
the label-based addressing), and how to prove "same console".

## 10. Open design questions and risks

Found while reading the code and writing this file. Each needs a decision or work; none is hidden by the status table.

1. **The main-card refusal is a development safeguard, not yet a product rule.** The writer refuses any disk with a partition
   labelled `SWITCH SD` (the owner's real card), whatever the person wants. An ordinary user's own card is the card to update, so
   "Update my games" and a policy run on their card need a per-card consent that is not a label match. Proposal: a card is
   *writable* only after the person marks it once ("this is a card I want this app to change", typed, stored with its disk
   signature); the hard refusal stays for a label the person sets as protected. Decision needed.
2. **The passwordless rule is as strong as the account.** `helper-install` lets the account run `elevated-apply` without a
   password, so anything running as that account can write a crafted delta into the emuMMC partition of any attached USB test card
   (it must read the card first, which the udev rule allows). It cannot touch other disks, other partitions or the main card
   label, and every range's old bytes must match, but it can corrupt an emuMMC. This is the price of "no prompt" and is stated in
   `tools/README.md`. A possible tightening: the elevated step accepts only deltas created by this program's own build step (a
   signature keyed by a secret the program keeps), at the cost of complexity. Decision needed.
3. **Whole-disk operations (clone) must not ride on the delta rule.** The sudo rule names `elevated-apply` only; a clone needs a
   second entry that is never passwordless (9.2). Decide that, and decide whether `helper-install` should ever grow a second rule.
4. **The installed helper is a copy, so it carries a protocol number (done).** The root-owned copy keeps its gates until
   `helper-install` runs again, so a rebuild must not nag. The copy reports a small integer protocol and the exact entry points it
   offers through the read-only `helper-protocol` command (`platform/helperproto.rs`); the program asks it and says "current" or
   "needs reinstall" (with the reason in plain words) only when the copy speaks an older protocol than the program needs, was made
   by a newer program that no longer serves this one, lacks an entry point the program calls, was made before protocol numbers
   existed, or cannot be asked. A copy in that state is never asked to write (the write is refused in three parts with the one
   command). Raise `PROTOCOL_VERSION` when the elevated entry point changes in a way another build could notice, and
   `MIN_HELPER_PROTOCOL` when the program needs the new behaviour. `self-update` offering the one command after an update that
   raised it is not built.
5. **A time-of-check gap on the delta file.** The elevated step hashes the delta's data, then reads it again to write; a file
   swapped in between writes wrong bytes (caught by the read-back, with the undo file written first) but only inside the emuMMC
   window the caller could write anyway. Copying the data into the elevated process's own memory or a root-owned temporary file
   removes the gap; accepted for now.
6. **Windows and macOS are compiled, not run.** The OS prompts, raw access and volume locking have never executed. The status
   table says compiled only; the first real run on each platform is a lab of its own. The GUI must not offer card writing on a
   platform until that lab passed.
7. **No Rust FAT32 check or repair.** The only repair tool was a script around `fsck.fat`, removed. A card with cross-linked
   clusters or a dirty bit is today fixed with the operating system's own tool. Decide whether to build a read-only FAT check first
   (cheap, reuses `fatraw`) and a repair later, or to point at the OS tools in the Card health screen.
8. **The GUI still blocks on a missing helper.** `helper_status` now also reports `method` and `ready` (the operating system prompt
   counts as ready), but the front end still reads `helper_installed`, so on a computer with polkit and no helper it asks for
   setup that is not strictly needed. A front-end change, not an engine one.
9. **The binary has three names.** `switch-sd-mgr` (the build output and every doc and example), `Switch_SD_Manager` (the portable
   package) and `switch-sd-manager` (what `--version` prints, which the release check `verify-portable.mjs` asserts). Help examples
   use `switch-sd-mgr`. Pick one and change the three places together.
10. **Update and clone rely on one label-based identity.** Labels are not unique and can be changed. The writer also checks the
    disk signature, size and first sector recorded in the delta, so a wrong card with the right label is refused; clone and policy
    cards must record the same identity.
11. **Reports and packages grow.** Update reports are small; clone packages are as big as the card's content (tens of GB). Where
    they live, how long they are kept and how the person is told are open.
12. **The unattended path needs a notification surface** (a desktop notification, a badge) that does not exist yet; without it
    "ready to apply" is invisible.
13. **Games left out of a clone stay registered.** `skip_game` removes a game's files from the plan, but the emuMMC that is copied
    (A and B) still lists it, so the new card would show it in the home menu without its data. Proposal: the build step unregisters
    the skipped games in the copy with the uninstall machinery (a delta on the new card); the alternative is to require removing
    them on the source first. Decision needed.
14. **The part size of a file-based emuMMC is assumed for a card the clone would make** (a real card was read on 2026-12-01: Hekate cuts at 0xFE000000, `docs/FORMATS.md`; the engine now takes the size from part `00` and never assumes it when it READS or writes one). The plan writes the NAND in parts of 0xFFFF0000 bytes (the largest multiple
    of 64 KiB below the FAT32 limit) unless the source is itself file-based, in which case it counts the source's parts. The size
    Hekate itself writes, the exact marker file and whether `emummc.ini` needs `sector=0x0` for a file-based emuMMC on a card that
    was cloned are to be confirmed against Hekate or in a lab; only the number of parts is affected, not the total.
15. **Saves per game are not decoded.** The emuMMC's save files are sized (count and bytes) from the USER partition, but which
    game each belongs to needs the save data index, which the code does not read yet. The screen shows the total.
16. **The partition-based GPP size is derived.** For a partition-based source the plan takes the NAND data as the partition minus
    24 MiB (16 MiB head, BOOT0, BOOT1), the layout `docs/FORMATS.md` describes; layout B uses it to size the files. Check it on a
    real card (the ignored test `real_card_category_sizes` prints it).
17. **Reading the emuMMC needs raw access.** Names, system software and games of a partition-based emuMMC are read from the card
    device, which needs the read rule `helper-install` sets up (see `helper-status`); sizes, categories and the fit never need it.
    A mounted folder shows no partition at all. The screen should say which numbers are exact and which are missing.
18. **Hekate's `backup/` is one tile with the saves.** It can hold the console's own NAND backups (including the console-unique
    PRODINFO) and 30 GB raw dumps. It is in "Saves and backups" because that is what it is, but the screen may want to show it
    apart and warn before it is left out. Decision for the GUI.
19. **Destination cluster size.** The plan assumes 64 KiB clusters (what the former preparation script made) and a 3 percent
    reserve; both are parameters. Many small files cost more with large clusters; the real choice belongs to the writer.
