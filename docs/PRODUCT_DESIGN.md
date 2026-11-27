# Product design: the Switch SD Manager

> Kid friendly, mother approved. Rust only. Safe by default. Premium in every pixel.

This is the contract every part of the project builds against. If a feature, screen or message does not
meet it, it is not done.

## 1. North star

A person who has never heard of NAND, NCA, emuMMC or hekate can plug in a memory card, see their games with
real artwork, and add, update, remove or move games with one clear button each, knowing that nothing can be
lost: every change is explained first, checked after, and can be undone. A power user gets the same engine
through the CLI and an MCP server, with every guarantee intact.

## 2. "Kid friendly, mother approved" rules (apply to every screen, message and command)

1. **Plain words.** No file names, hex ids, NCA/cnmt/emuMMC jargon in the default view. "Your game", "the
   update", "extra content", "memory card", "console storage". Technical details live behind a "Details"
   disclosure, never on the main path. Every term the app must use has one glossary entry and one tooltip.
2. **One obvious next step.** Each screen has one primary button, labelled with a verb the user would say
   ("Add games", "Update my games", "Make room"). Danger buttons are never primary and never the default focus.
3. **Say before, show after.** Before any change: a plain-language summary ("This adds 3 games using 4.2 GB of
   your memory card. Nothing else changes."). After: a result you can see ("3 games added. Your card is
   safe."), plus an **Undo** that works.
4. **Safe by default.** Dry run first, always. Defaults keep tickets, keep saves, never touch the main card,
   refuse anything unfamiliar. The destructive options exist but are named honestly and need a second,
   differently-worded confirmation ("Type the game's name to delete it").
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
    policy the user approved, with a report afterwards).

## 3. Engineering principles

- **Rust only at runtime and for tooling that ships.** No Python, no shell scripts, no external tools
  (`lsblk`, `fsck`, `dd`, `losetup`) required to use any feature. The only non-Rust code is the web front end
  (TypeScript/React) and the platform build scripts. Developer-only checks may use Node already present for
  the front end.
- **One engine, three faces.** All behaviour lives in the Rust `core` crate behind one typed API
  (`core::api`). The GUI (Tauri commands), the CLI and the MCP server are thin adapters over it. A feature
  that exists in one face exists in all three, with the same JSON.
- **Plan, build, review, apply, verify, undo.** Every mutation is a pipeline: PLAN (read-only, refusals and
  warnings), BUILD (produces an artifact: a delta file, image copy or staged files, never touching the card),
  REVIEW (the summary and the touched-regions list), APPLY (the only step that writes the card, via the
  platform's elevation, with identity and old-bytes checks), VERIFY (read back and re-inventory), UNDO.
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
| **Make room** | Space map per game; advisor ("these 3 games are big and not played lately"); finds leftovers (content nothing uses, empty folders, duplicates); move between console storage and card; remove with undo. | "Free up space without losing anything you love." |
| **Card health** | Is the card OK: file-system check, archive bits, folder structure, mismatched or missing content, free space, speed hint; one-click safe repair. | "Is my card healthy?" with a green tick or a clear fix. |
| **System software (firmware)** | Update the emulated console's system software from a verified download or file, with the same plan/undo flow. | "Update the system the safe way." |
| **Homebrew and tools** | Existing catalog/update features (Atmosphere, Hekate, overlays) in the same visual language. | unchanged, now consistent. |
| **Backups and undo** | Every change keeps an undo; list, restore, and prune. | "Changed your mind? Put it back." |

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

## 6. Quality bars

- Every user-facing string in a locale file; copy reviewed against section 2.
- Every operation has: a dry run, a progress model, cancellation, an undo story and a test.
- Every error type maps to the three-part message.
- GUI: keyboard and screen-reader pass, light/dark, 1280x720 and small window, 1000+ games stays smooth
  (virtualized lists), icons cached.
- Performance targets: warm library scan of 500 packages under 2 s; inventory of a card under 3 s; no UI
  freeze (all work off the UI thread); memory bounded for 30 GB packages.
- Security: no shell-outs with user input, no arbitrary-path writes (allow-lists), elevation only for the
  card-write step, secrets never logged.

## 7. Milestones

1. **Foundation (in progress):** titleinfo (names, artwork), library, API + MCP, parity review (done).
2. **Platform and purge:** Rust-only card layer and elevation on all three OSes; Python and shell tools
   removed or ported; CI guard.
3. **Core P0:** compressed packages in the installer, persistent queue with resume, card health and cleanup
   advisor, move between storages (after one console lab), firmware updater on the delta writer.
4. **Experience:** design system, My Games, Add games, Update my games, Make room, Card health, onboarding,
   Help, accessibility and localization.
5. **Automation:** scheduled update and extra-content runs from several sources with pins and reports.
6. **Release:** signed builds for the three platforms, real-card certification on each OS, public docs.
