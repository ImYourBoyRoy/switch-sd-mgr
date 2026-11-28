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
   operating system's own prompt, requested only for the final card-write step, with a plain explanation.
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
| **System software (firmware)** | Update the emulated console's system software from a verified download or file, with the same plan/undo flow. | "Update the system the safe way." |
| **Homebrew and tools** | Existing catalog/update features (Atmosphere, Hekate, overlays) in the same visual language. | unchanged, now consistent. |
| **Backups and undo** | The changes that can still be put back (installs, updates, tidy-ups) with their undo files; a finished move or removal is not listed. | "Changed your mind? Put it back." |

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
- **Clone to a new SD card** is an idea, not built: copy a whole card (games, emuMMC games and saves, system software,
  settings) to one or several new cards for the same console, with plan, review and verify like every write.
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

Status: that Rust writer is the command line `delta-apply` / `delta-undo`. It is tested with fake devices and on a
read-only dry run on Linux and only compiled for Windows and macOS. The GUI, the MCP server and the queue still apply
deltas through the legacy sudo helper (`tools/card/apply-delta.sh`, Linux only) that every real-card lab so far used.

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

Status on 2026-11-27. **Done** means built and tested; "proven on hardware" is said only where a lab on a real
console confirmed it.

1. **Foundation: done.** titleinfo (names, artwork), library, API and MCP server, parity review.
2. **Platform and purge: in progress.** Done: the Rust card layer (device enumeration, guarded raw write, elevation
   prompts, `delta-apply`, `delta-undo`, `device-hash`) and the CI guard against Python and unlisted shell scripts; the
   lab tools (`lab-capture`, `lab-diff`) are Rust and `tools/lab` and `tools/research` are gone. Open: the card scripts
   in `tools/card/` are still in the tree because the GUI, MCP and queue still apply through the legacy helper and the
   Rust writer has not yet been the writer in a real-card lab; Windows and macOS are compiled only, never run.
3. **Core P0: mostly done.** Done: compressed packages in the installer, the persistent resumable queue, card health
   with space map and advisor, the move (`move`, `move-repair`, finish journal), export-first and bulk removal, the
   install space check. Install, move both ways, `move-repair`, export-first removal and the memory-card removal finish
   are **proven on hardware**. Next: the firmware updater on the delta writer (today the offline firmware install
   writes an image file only; the app can plan it and check the installed version), orphan and stale content cleanup
   actions, a ticket manager.
4. **Experience: in progress.** Done: the design system and component kit; My Games, Add games, Update my games, Make room,
   Card health, Backups and undo and the Waiting list on the real commands; first-run card screen. Open: a screen for the
   half-moved repair (its engine, commands and plain choice names exist), system software in the GUI beyond status, onboarding and Help
   copy for the new screens, the accessibility and localization pass (English only today), and a real-hardware click-through
   of every screen.
5. **Automation: next.** Scheduled update and extra-content runs from several sources with pins and reports. The building
   blocks exist (`library_plan` with pins, the queue); the "check automatically" switch on the update screen is stored
   but nothing runs on a schedule yet. The idea "clone to a new SD card" is parked here.
6. **Release: later.** Signed builds for the three platforms, real-card certification on each OS, public docs.
