# Architecture and file map

> Kid friendly, mother approved. Rust only. Safe by default. See [PRODUCT_DESIGN.md](PRODUCT_DESIGN.md) for the contract
> and [API_SURFACE.md](API_SURFACE.md) for the exact commands. This file says where everything lives.
> **Every tracked source file must appear in the index below** (the repository policy test enforces it): add a row when
> you add a file, remove it when you delete one.

## Shape of the program

```
React/Tauri GUI (src/) ─┐
CLI (src-tauri/src/main.rs) ─┼─> core::api (typed requests/results, progress, cancellation, one operation lock)
MCP server (core/mcp.rs) ─┘        │
                                   ├─ planners: installplan, uninstallplan, moveplan, library, queue, cardhealth
                                   ├─ names of extras (read-only): titlenames; card care (read-only): cardfacts, cardrecord, careonline (rate-limit aware), catalog (app catalogue), careapps, fwverdict -> care (care_cards, care_status, firmware_latest, icon_get, catalog_list); the game library (read-only): library (index, streaming scan) -> gamelibrary (library_folders, library_list, library_game, library_select); guard = the one main-card write switch
                                   ├─ make this card current (files): carecurrent (plan, build) -> carestage (sources, proven downloads, staging) + carefirmware (firmware: prove, unpack, place in firmware/) -> carewrite (the one journaled, undoable file writer; `WritableCard` is the gate that asks `guard`)
                                   ├─ firmware into the card's emuMMC (offline, through the delta writer): emmcfw (plan, delta build on an overlay, read-back) over fwinstall + bootimages + ncmdb + savefs
                                   ├─ restore the card's emuMMC from a backup image (through the delta writer): emmcrestore (window from the MBR, streaming compare, ranges, delta build, read-back)
                                   ├─ engines: installer, titleops, mover, savefs, nand, ncmdb, sdstorage, ncz, nspfile, nspwrite
                                   ├─ card writer: overlay (copy-on-write), deltaapply, cardapply, platform::{devices, rawio, elevate, helper}
                                   └─ journals: finishjournal (SD cleanup after the delta), queue
```

One engine, three faces: the GUI (Tauri commands in `commands/`), the CLI (`main.rs`) and the MCP server are thin adapters
over `core::api`. A write is always plan, build, apply, finish, verify: the plan is read-only, the build produces a delta or
staged files, the apply is the only step that writes a card's console-side data, the finish step does the
memory-card-side work after the console-side delta is in place, and verify reads back. One card writer exists: the Rust
`delta-apply` / `delta-undo` engine (`core/deltaapply.rs`, `core/cardapply.rs`, `platform/`). The command line, the GUI, the MCP
server, the queue and the `games` commands all reach it through `core/api.rs` (`apply_delta`, with a `CardWriter` so tests never
touch a card). It asks for administrator rights in the way each platform does: on Linux, after the one-time
`sudo switch-sd-mgr helper-install` (`platform/helper.rs`), sudo runs a root-owned copy of this program's `elevated-apply` entry
point without a password; without the helper, and on Windows (UAC) and macOS (the administrator dialog), the operating system's
own prompt appears. The elevated entry point re-checks every gate itself and never trusts its caller. No Python and no shell or
external tool is required to use any feature; shell scripts exist only for building and packaging (`tests/repo_policy.rs`).

## Where state lives

- Console keys: `keys/prod.keys` (git-ignored), located by `core/keyfile.rs` (`resolve_for_card`: the environment, then the card's OWN `switch/prod.keys`, then the workspace keys folder, then `~/.switch`; another card's keys are never used for a card); values are never returned or logged. The card facts carry `keys_source` and a `console_fingerprint` (a short hash code), never a key.
- The app's own files (settings file, data folder with `sources.json`, the private keys folder): beside the program in a portable package
  (a `configs/` folder or a settings file next to it), otherwise in the per-user folder (`$XDG_DATA_HOME` or `~/.local/share`, `~/Library/Application Support`,
  `%APPDATA%`, each with `switch-sd-mgr/`), chosen by `core/userdata.rs`; the reviewed public configs are compiled into the program and seed a missing data folder.
- Library sources and index: the command line uses `<workspace>/configs/library.json` and `library-index.json`; the GUI and the MCP
  server (`core/api.rs`) use `library.json` in the user config folder and `library-index.json` in the user cache folder under
  `switch-sd-mgr/` (`XDG_CONFIG_HOME` / `XDG_CACHE_HOME`, else `~/.config` / `~/.cache`; `APPDATA` / `LOCALAPPDATA` on Windows); the work queue: `~/.switch-sd-mgr/queue.json`;
  delta files, undo files and the finish journal (`finish-journal.json`): `~/switch-sd-backups/`. Each library folder has a `purpose` (`games` by default) and the index also holds each game's name, maker, version label and artwork file (`icons/` in the same cache folder), read once per package at a scan.
- The Game names database (`blawar/titledb`'s `US.en.json` reduced to id, name, publisher and picture hash; looked at once a day when the app starts unless the person turned that off, `core/namesdb.rs`): `title-names.json` in the user cache folder, its switches in `names-db.json` in the config folder (`core/titlenames.rs` reads it). What each console's Control content said (`control.nacp`) is kept in `controls/<console code>/` in the cache folder, next to the pictures in `icons/`. The card care status's online answers (NinUpdates feed, Atmosphere and Hekate releases, the firmware source's catalogue) and their validators for conditional requests: `care-online.json` in the user cache folder (`core/careonline.rs`). A card's own records live on the card (`switch/switch-sd-mgr/installed.json`, read only for now); libget's are in `switch/.get`.
- "Make this card current" work (`core/api.rs` `care_dirs`): saved plans, proven downloads and staged files under `care/` in the user cache folder (`plans/<hash>.json`, `downloads/`, `stage/<hash>/`), the release answers in `care-releases.json` and the package file lists in `care-packages.json` there, and one folder per run in `~/switch-sd-backups/care/<run>/` (the saved old files in `blobs/` and the undo record `run.json`). On the card itself: the record `switch/switch-sd-mgr/installed.json`, and, only while a run is in progress or stopped, its journal `switch/switch-sd-mgr/journal/<run>.jsonl` and temporary files `switch/switch-sd-mgr/tmp/<run>/`.
- Lab captures and scratch: `scratch/` (git-ignored). The file-level lab tools keep their journal and baseline manifest of a real card in `lab-journal/` and their reports in `lab-reports/` under the per-user data folder (`switch-sd-mgr/`); nothing there is part of the repository (`docs/TESTING.md`).

## The data layer (what the screens read, how long it is kept, what forgets it)

Every screen reads through one shared store (`src/api/dataStore.ts`, `src/api/cachedApi.ts`; `GamesApiProvider` wraps the engine, so screens still call `useGamesApi()`). The same read is asked of the engine once,
whoever asks and from whichever screen; two askers at the same time share one request, and a request is never cancelled (the engine's one-operation lock is never left busy by a screen that went away). Nothing is
read again because a screen opened, a tab changed or the window got focus.

| Read | Kept until | Forgotten by |
|---|---|---|
| Care status of a card (`care_status`: start-up files, apps, firmware; it carries the engine's own saved online answers and their age) | 20 minutes at most | Look again (the only thing that asks the online sources: `refresh`; the engine asks a host at most every two minutes), a change to the card's start-up files, apps, boot menu or firmware, the card plugged or unplugged |
| The card's games, space report, health report, firmware, update plans, the library list compared with the card | 20 minutes at most | Check again, a change to the games (install, update, remove, move, repair, undo), the card plugged or unplugged; the names list changing forgets the games' names everywhere |
| Where the card's games live (`facts.games`) | 20 minutes at most | a change to the card's own files, the card plugged or unplugged (a games change leaves it) |
| Library folders and the library list | 60 minutes at most | a folder edit or a look-through; read live while a look-through runs; a folder the engine hints `changed` asks for the update plan again |
| Waiting list | 2 minutes (other tools add to it) | running or clearing it |

A write forgets only the slices it affects, when it ends (also when it fails half way); a read that began before a change is returned to its asker and never stored. `peek` draws what is stored at once (no flash of a
loading scene when a screen is opened again) and `fresh` is the person's own button. Cards that appeared, vanished or changed identity in the list of attached cards lose what was stored for them. The pages show honest
ages ("Checked online 4 minutes ago", "The card was read 6 minutes ago"). The engine side has no card-revision cache: `care_status` reads the card's files each time it is asked (see `docs/TESTING.md`, "Engine calls").

## File index

### `(root)`

| File | What it does |
| --- | --- |
| `AGENTS.md` | Agent guide: the contract, hard rules, safety, how to build and test. |
| `BRAND_GUIDE.md` | Product promise, voice, visual direction, game hierarchy and NXVault reference boundary. |
| `Build.bat` | Windows double-click build script that runs the full build. |
| `CLAUDE.md` | Claude Code notes; imports AGENTS.md. |
| `eslint.config.js` | ESLint flat configuration for the front end and scripts. |
| `Makefile` | Developer checks (fmt, clippy, tests, fake-card scenarios, front end, CLI build), real-card lab target and Linux portable artifact target. |
| `package.json` | Front-end package manifest and npm scripts. |
| `rust-toolchain.toml` | Pins the Rust toolchain used locally, in CI and on the build server. |
| `vite.config.ts` | Vite build configuration, including the split of third-party code into its own `vendor` file. |
| `vitest.config.ts` | Vitest configuration. |

### `.claude`

| File | What it does |
| --- | --- |
| `.claude/launch.json` | Preview launch configuration for the GUI (gui-dev). |

### `.claude/skills/card-lab`

| File | What it does |
| --- | --- |
| `.claude/skills/card-lab/SKILL.md` | Project skill: how to run a hardware lab on the SWITCHTEST card safely. |

### `.github`

| File | What it does |
| --- | --- |
| `.github/dependabot.yml` | Dependabot rules for GitHub Actions, cargo and npm. |

### `.github/workflows`

| File | What it does |
| --- | --- |
| `.github/workflows/ci.yml` | Opt into Node.js 24 for all actions before the forced June 16 2026 deadline |
| `.github/workflows/README.md` | Notes on the CI and release workflows. |
| `.github/workflows/release.yml` | Build all platform artifacts through the same portable workspace assembler used locally. |

### `docs`

| File | What it does |
| --- | --- |
| `docs/API_SURFACE.md` | API surface for the GUI (and agents) |
| `docs/ARCHITECTURE.md` | This file: the shape of the program and an index of every tracked source file. |
| `docs/DESIGN_SD_CARE.md` | Design: the My SD screen, Make this card current, the Game library screen, catalogue, firmware, RCM and remote options, build phases |
| `docs/FORMATS.md` | Formats learned from real hardware |
| `docs/LIBRARY.md` | Package library and update planner |
| `docs/PARITY.md` | Feature parity and gaps: console content management |
| `docs/REFERENCE_INSTALL_STORAGE.md` | Outside reference (not authoritative): where an installed game lives, what an install touches, the operation matrix and write policy, with an audit of it against FORMATS.md |
| `docs/PRODUCT_DESIGN.md` | Product design: the Switch SD Manager |
| `docs/PUBLIC_REPOSITORY_AUDIT.md` | Repository completeness review — 2026-11-25 |
| `docs/TESTING.md` | Testing layers, Remote_Build flow, hardware-lab safeguards, secrets and privacy policy. |
| `docs/UX_AUDIT.md` | UX audit: preliminary browser audit (findings 1 to 10) and the deeper second pass (findings 11 to 53, screens x viewports x themes matrix, measured contrast and targets, hard-coded string inventory, glossary, simplify and missing lists, phased backlog, quick wins); records native and real-data limits. |
| `docs/TOOLKIT_ROADMAP.md` | Toolkit roadmap: maintaining a modded Switch end to end |
| `docs/UPDATE_AUDIT.md` | Dependency and toolchain audit, refreshed 2026-11-30. |
| `docs/UX.md` | UX: how the app talks and behaves |

### `scripts`

| File | What it does |
| --- | --- |
| `scripts/build.ps1` | PowerShell helper: build. |
| `scripts/build.sh` | Shell build helper. |
| `scripts/build-linux-portable.sh` | Linux-only build, portable package assembly, artifact verification and SHA-256 output. |
| `scripts/Check-Env.ps1` | PowerShell helper: Check-Env. |
| `scripts/check-release-metadata.mjs` | Checks that versions agree across package, Cargo and Tauri config before a release. |
| `scripts/check-styles.mjs` | Style check: design tokens only, no stray colours, and no `animation` or `transition` outside `prefers-reduced-motion: no-preference` (npm run styles:check). |
| `scripts/check-styles.d.mts` | Types for `motionOutsideNoPreference`, the one function of the style check that the front-end tests import. |
| `scripts/Clear-Cache.ps1` | PowerShell helper: Clear-Cache. |
| `scripts/make-fake-sd.mjs` | Builds a fake SD card folder for tests. |
| `scripts/package-portable.mjs` | Assembles the portable workspace bundle for each platform. |
| `scripts/public-configs.mjs` | Copies only the reviewed public JSON configs into release packages. |
| `scripts/publish.ps1` | PowerShell helper: publish. |
| `scripts/Run-Tests.ps1` | PowerShell helper: Run-Tests. |
| `scripts/set-version.ps1` | PowerShell helper: set-version. |
| `scripts/Sync-Dependencies.ps1` | PowerShell helper: Sync-Dependencies. |
| `scripts/verify-portable.mjs` | Verifies an assembled portable bundle. |

### `scripts/tests`

| File | What it does |
| --- | --- |
| `scripts/tests/portable.test.mjs` | Tests for portable packaging. |

### `src`

| File | What it does |
| --- | --- |
| `src/app-types.ts` | The screens the sidebar can show (`ActiveTab`), the activity log entry, the app's folders and the UI settings. |
| `src/App.css` | Style entry point: imports the stylesheets in order. |
| `src/App.tsx` | Application shell: the sidebar (My SD, Homebrew, Boot menu, Firmware, Games, Card care, then Settings and Help; no "Advanced"), the activity log Help shows, the first-run setup, the routes (screens load on demand) and the keyboard layer (command palette and shortcuts). Since 2026-12-23 it is the app frame: sidebar, the fixed page bar slot, the one scrolling content area, the status bar, and the slots screens draw into (`ShellSlotsProvider`). |
| `src/App.test.tsx` | The shell against the mock engine: one window title per screen, the sidebar in order with nothing under "Advanced" and no retired screen, nav sections that are not headings, the clone preview mark, the Games badge from the games plan, the Waiting list only when something waits, Settings without wipe or reset, and Help's Activity. |
| `src/noZoom.ts` | Keeps the app from zooming like a web page: cancels Ctrl + wheel, Ctrl + plus/minus/zero and pinch gestures; started once from `main.tsx`. |
| `src/noZoom.test.ts` | Tests for `noZoom.ts`: the zoom inputs are cancelled, plain scrolling and typing are not, and it can be switched off. |
| `src/main.tsx` | Front-end entry point: chooses the engine (the real one for an installed app; the mock engine and, in development, the demo bridge are loaded on demand only for the preview and `?mock=1`) and mounts the shell, or the hidden loader gallery for `?mock=1&gallery=1`. |
| `src/theme.test.ts` | Tests for the theme choice (system by default). |
| `src/theme.ts` | The colour theme: system, light or dark, resolved onto `data-theme` before the first paint. |
| `src/vite-env.d.ts` | Vite type declarations. |

### `src-tauri`

| File | What it does |
| --- | --- |
| `src-tauri/build.rs` | Tauri build script. |
| `src-tauri/Cargo.toml` | Rust crate manifest and dependencies. |
| `src-tauri/tauri.conf.json` | Tauri application and bundle configuration. |

### `src-tauri/src`

| File | What it does |
| --- | --- |
| `src-tauri/src/clihelp.rs` | The one-line description and the examples of every command-line command, in one table; tests parse every example and check every command, flag and file named in any help text. |
| `src-tauri/src/gamescli.rs` | The command line face of the game manager: `games <tool>` generated from the MCP tool list (same names, arguments and JSON), exit codes, the three-part error, and `self-update`. |
| `src-tauri/src/labcli.rs` | The command line face of the hardware-lab tools: `lab-files-capture`, `lab-files-diff`, `lab-fake-card`, `lab-fixture-older`, `lab-fixture-modified`, `lab-fixture-clean` and `lab-run` (thin: target, call, print, exit code; a real card needs `--yes`). |
| `src-tauri/src/lib.rs` | Tauri application state, update orchestration, and shared command services. |
| `src-tauri/src/main.rs` | Command-line and desktop entry point for Switch SD Manager. |

### `src-tauri/src/commands`

| File | What it does |
| --- | --- |
| `src-tauri/src/commands/app_update.rs` | Tauri commands `cmd_app_update_check` and `cmd_app_update_apply`: update this program from its GitHub releases (thin wrappers over `core/selfupdate.rs`). |
| `src-tauri/src/commands/blacklist.rs` | Tauri commands for blacklist. |
| `src-tauri/src/commands/care.rs` | Tauri commands of card care (and the boot menu: `cmd_boot_menu_status`, `cmd_boot_menu_plan`, `cmd_boot_menu_apply`, `cmd_boot_menu_undo`; and your own files: `cmd_own_files_status`, `cmd_own_files_plan`, `cmd_own_files_apply`, `cmd_own_files_undo`, `cmd_own_files_save_plan`, `cmd_own_files_save`): `cmd_care_cards`, `cmd_care_status`, `cmd_firmware_latest`, `cmd_firmware_fetch` (download and prove a system update, this computer only), `cmd_firmware_place` (the one-command Daybreak route), `cmd_emummc_firmware` (offline into the emuMMC through the delta writer), `cmd_emummc_restore` (the emuMMC back from a backup image, through the delta writer), `cmd_emummc_backups`, `cmd_emummc_backup_plan`, `cmd_emummc_backup`, `cmd_emummc_backup_verify`, `cmd_emummc_backup_record` (the backups repository: made on this computer, the card only read), and make-current `cmd_care_plan`, `cmd_care_build`, `cmd_care_apply`, `cmd_care_verify`, `cmd_care_undo`, `cmd_care_runs`, `cmd_care_leave_alone` (remember "leave this one alone" in the card's record); thin wrappers over `core::api`, the same JSON as the MCP tools and `games care-*`. |
| `src-tauri/src/commands/configs.rs` | Tauri commands for configs. |
| `src-tauri/src/commands/games.rs` | Tauri commands of the game manager: installed titles, install, uninstall, move and card health |
| `src-tauri/src/commands/homebrew.rs` | Tauri commands for homebrew. |
| `src-tauri/src/commands/keys.rs` | Reports whether the console keys file is set up, without ever returning a key. |
| `src-tauri/src/commands/mod.rs` | Domain-specific command aggregators for Switch SD environment manager. |
| `src-tauri/src/commands/paths.rs` | Tauri commands for paths. |
| `src-tauri/src/commands/setup.rs` | Tauri commands of the first-run setup: `cmd_setup_status` (what is already set up, read-only, counts only) and `cmd_setup_keys_folder` (the empty private keys folder); thin wrappers over `core::api`. |
| `src-tauri/src/commands/sources.rs` | Tauri commands for sources, including the starter set (`cmd_restore_default_sources`, built in as a fallback) and the file import, with errors as `ApiError` objects. |
| `src-tauri/src/commands/sysmodules.rs` | Tauri command boundary for sysmodule operations. |
| `src-tauri/src/commands/ui.rs` | Tauri commands for ui. |
| `src-tauri/src/commands/updates.rs` | Tauri commands for updates. |
| `src-tauri/src/commands/utilities.rs` | Tauri commands for utilities. |

### `src-tauri/src/core`

| File | What it does |
| --- | --- |
| `src-tauri/src/core/api.rs` | One service layer over the console-content features (cards, titles, plans, builds, the card write through `CardWriter`, export, helper status), its error type with the three-part plain messages, and the gate-to-error mapping of a refused write. |
| `src-tauri/src/core/appstorage.rs` | What the app keeps on this computer and how to free it safely: the items (downloads, prepared changes, caches, the names list, undo files, saved old files, backups), `status` with sizes, `plan` (every path with its size and why, what stays, a plan hash), `apply` (plans again, needs the hash, removes only direct children of the app's own folders, never follows a link, never anything changed in the last hour, never the newest saved copy of a card, never what a waiting plan, an unfinished run or an unfinished finish-journal entry still needs, never backups, cards or keys), the retention settings (`storage.json`) and the once-a-day automatic run of downloads and unneeded prepared files only. Tests use temporary folders. |
| `src-tauri/src/core/archive.rs` | Safe archive extraction and single-file installation. |
| `src-tauri/src/core/backup.rs` | Transactional core SD backup/restore with bounded, traversal-safe ZIP handling. |
| `src-tauri/src/core/bootimages.rs` | Boot image packages (BCPKG2 partitions) implied by a firmware package. |
| `src-tauri/src/core/bootini.rs` | A line-preserving reader and editor for Hekate's boot menu files: every line keeps its exact text and ending (CRLF, LF, mixed, none on the last line, a BOM), a `[Name]` block is a view over its own lines (captions directly above it move with it), and an edit changes or inserts only the lines it is about (a key's value, a name, a caption, a move, an appended entry, a settings section); `line_diff` counts which lines stay byte for byte. Property-style tests round-trip thousands of awkward files byte for byte. |
| `src-tauri/src/core/bootmenu.rs` | The boot menu of a card: `status` reads `bootloader/hekate_ipl.ini` and `bootloader/ini/*.ini` in plain words (kind of each entry, caption, default and waiting time, the files each entry points to, the card's emuMMC and Atmosphere facts, three-part problems, the three templates), `plan_change` plans ONE change (add, rename, caption, move, set or clear the default, waiting time, picture, remove) with its refusals and warnings and the exact new text, `plan_hash`, the saved plan, `build_stage` (one `Put` per file for the care writer) and `verify_files` (read-back and untouched-line check). Writes nothing itself. |
| `src-tauri/src/core/cardapply.rs` | The flow behind `delta-apply`, `delta-undo` and the hidden `elevated-apply`: pre-flight and plan, elevation through the helper or the OS prompt, the elevated half that re-runs every gate, the result file. |
| `src-tauri/src/core/cardcompare.rs` | Read-only comparison of a release archive (or single file) against what is already on a card. |
| `src-tauri/src/core/cardfacts.rs` | What a card says about itself, read-only: classification by content (Switch card, blank, needs format, data card, payload dongle, not mounted), Atmosphere's version and supported firmware from the `package3` header, Hekate's version from the payload's version block, the firmware folder, signature patches, themes and background modules, the emuMMC; synthetic-byte and real-header tests. |
| `src-tauri/src/core/cardgames.rs` | Where a card's games live and what the app may do with them, one truth for every face: `emummc`, `sysnand` (the console installed them into the card's own `Nintendo` folder) or `unknown`; `can_list`, `can_change` (move, remove, remove an update or extras), `can_install`, and the three plain parts of why a change is refused; the refusal the engine gives on every face. Needs no key and no network. |
| `src-tauri/src/core/cardhealth.rs` | Read-only card health check, space map and "what can I free" advisor; archived games and archived parts are Info notes, never a problem. |
| `src-tauri/src/core/cardrecord.rs` | Readers for the card's own install record (`switch/switch-sd-mgr/installed.json`, whole or summarised; the record is WRITTEN by the care apply as one more journaled file, and by `care_leave_alone` through `with_left_alone`, the pure rule that sets or clears "leave this one alone" without inventing what the record does not know) and the Homebrew App Store's records (`switch/.get`; no writer yet. |
| `src-tauri/src/core/cards.rs` | Read-only listing of the USB cards attached to the computer, by label and role; finds a card's emuMMC of either kind (`locate_nand`: partition or files) and raises a card with a file-based emuMMC to a Switch card. |
| `src-tauri/src/core/care.rs` | Card care, read-only: composes the card facts, the card's records, the online facts and the firmware verdict into `care_cards`, `care_status` (with the plain `issues` list) and `firmware_latest`. |
| `src-tauri/src/core/careonline.rs` | The online facts of card care: the NinUpdates feed, what the latest Atmosphere (source headers) and Hekate (release notes) support, the firmware source's catalogue, the app catalogue and the latest release of the apps found on a card; GitHub's web feeds before its API, approved hosts only, conditional requests, a cache that remembers "try again at" (Retry-After, X-RateLimit-Reset), no repeat inside two minutes, refresh only on request, offline fallback. |
| `src-tauri/src/core/carecurrent.rs` | "Make this card current", plan and build: what is behind or missing on one card (from the care status), where each newest version comes from (the recorded origin, a GitHub release or the Homebrew App Store), what proves each download, the Home Menu themes switched off first, what was left out and why, the space, the plan hash over the card's identity and the bytes the plan relied on; the saved plan; `build_plan` (needs a `&WritableCard`). Reads the card; writes nothing to it. The selection: every thing that can be ticked is a `choices` row (selected, left alone, locked, required by), every step says what it is required by and why, the Home Menu themes follow Atmosphere, the firmware pulls in the start-up files too old to start it (emuMMC route) or the plan is refused, and a thing the card's record says to leave alone is never planned. The identity gate for store packages: a store package for an entry with title ids must ship that module's `atmosphere/contents/<title id>/` folder, else the entry's own release is used (warning `store_other_packaging`) or the entry is left out as `other_packaging`. `PlanOptions::remove` takes apps off the card: per app one `remove` step (`kept`, `kept_total`), the proven files from `careremove`, `remove_*` refusals in `left_out`, a `remove_breaks_dependants` warning, `SavedPlan::removals` and the removals in the digest and the plan hash. |
| `src-tauri/src/core/carecontent.rs` | Content-proven currency of the apps on a card: the cache of package file lists (`care-packages.json`, key `id@version`, with the names inside each package's program files), `plan_move` (an app kept loose in the old layout whose newest package keeps it in a folder of its own: proves the old program file is the same app, by the install record's checksum or the name inside the file, so the update moves it; docs/DESIGN_SD_CARE.md 41), `plan_chosen_replace` (where nothing proves it, the files the app knows are its own, replaced only when the person chose the newest build), the version of a boot payload from the bytes of a remembered package's `.bin`, the verdict of a package against a card (every program file present and equal, a settings file kept when it differs), and `refine_apps`, which puts that proof into the care status (current by identical files, one row per package, counts and summary recomputed). Reads the card; writes only the cache file. `store_package_fit` (the identity test of a store package for a module entry) and the refusal of a chosen replace that would put a Hekate `.kip` in an Atmosphere module's place (`kip_swap`). |
| `src-tauri/src/core/careremove.rs` | Taking an app off a card, read-only: which files are PROVEN to be the app's (the install record with its checksums, the Homebrew App Store's list, byte for byte a file of a remembered package, the app's own program file, a background module's own files in its own title id folder, known companion files), what stays (settings, saves, config folders, changed files, folders that still hold anything), what may never go (Atmosphere, Hekate, system software, themes, boot-menu entries, games, console data), the three-part `remove_*` refusals and the dependants warning (overlays without the Overlay Loader or their menu). The build and the writer do the removal. |
| `src-tauri/src/core/caretidy.rs` | Card tidy-ups for the care plan (`PlanOptions::tidy`), read-only: `static_patches` (every file of the documented signature patch folders and `bootloader/patches.ini`, then the emptied folders deepest first, and the parent only when nothing else is in it; only while sys-patch is installed, and the person's own patches in the same parents are never listed) and `empty_folders` (the empty hash folders of an emuMMC's own Nintendo folder, with Card health's definition of empty; refused in three parts for a card whose games this app cannot change). Each is a `StageRemoval` with `tidy: true` and folders (`dirs`), turned by `carestage` into `Op::Remove` and `Op::RemoveDir`; `card_empty_folders` is also what annotates Card health's `card_tidy` fix. |
| `src-tauri/src/core/carehekate.rs` | The truth about Hekate on one card, from ALL of its files: the payload copies (`bootloader/update.bin`, the copy Atmosphere restarts into when it is Hekate's, and `hekate_ctcaer_*.bin` in the main folder, each judged by its version stamp), Nyx (`bootloader/sys/nyx.bin`, its stamp at 0x9C against the Nyx version of the newest release) and, when the release's file list is remembered, every other file of the release under `bootloader/` byte for byte (the person's own `hekate_ipl.ini`, `ini/`, `res/` and `payloads/` aside). `evaluate` gives the set (`current`, `behind` or `not_checked` and the list of old files), `status_of` the one word of the row, `describe` the plain sentence. Pure apart from reading the files it compares. |
| `src-tauri/src/core/carefirmware.rs` | Firmware for "make this card current": reading a system update zip (central directory rules: only `<32 hex>.nca` and `.cnmt.nca` files, a plausible count, no key-like name, no path that leaves the folder, no link or folder), streaming reads and unpacking that check the CRC and that every NCA's own SHA-256 starts with its name, `spec_of` (a published SHA-256 is required), `fetch_and_verify` (the four checks of `firmware_fetch`: checksum, archive, contents, space), `build_item` (the build's part), `place` (the operations for the card's `firmware/` folder: older `.nca` files removed and saved, the rest never touched, or with the person's approval every file in the folder saved and removed), the card's folder facts, `is_placed`, and the plain Daybreak steps. |
| `src-tauri/src/core/carestage.rs` | Sources and staging for "make this card current": the `Sources` trait (a fake in tests; `NetSources` on the approved-host downloader), proving every download (size, SHA-256 or the store's MD5, the whole zip), the safe unpack (an app's loose top-level `.bin` goes in `bootloader/payloads/`), the exact file list with final hashes, config merges, the person's own settings kept, stale files proven by the install record or an older Hekate payload's own block, and the card's new record. Writes only on this computer. `BuildInput::removals`: every file of a removal is checked against the plan's checksum and becomes an `Op::Remove`; the app leaves the record. |
| `src-tauri/src/core/carewrite.rs` | The one writer of "make this card current": `WritableCard` (the gate: asks `guard`), the staged operations (put, remove, switch a theme off), the journal on the card, the saved old files and run record on this computer, apply with resume after a stop, exact undo, verify, FAT name handling. A kill at any boundary resumes or rolls back. A run that wrote no card record (a boot menu change) leaves no empty `switch/switch-sd-mgr` folder behind. `Op::RemoveDir` removes ONE empty folder from a short allow-list (`dir_removal_allowed`), re-checks it is empty at the pre-check and right before the removal, and the undo makes it again (run records that remove folders are version 2). |
| `src-tauri/src/core/catalogaudit.rs` | Read-only health audit of the update catalog. |
| `src-tauri/src/core/cleaninstall.rs` | Clean-install helpers: purge exactly the files a package owns before its new version lands, |
| `src-tauri/src/core/clock.rs` | The one place the clock is read and times are written or read back (on `jiff`, which replaced the unmaintained `chrono`): saved record times as RFC 3339 in UTC (`+00:00`, 0/3/6/9 fraction digits), `Z` to the second for backup records, `YYYYMMDD-HHMMSS` file-name stamps, lenient RFC 3339 and RFC 2822 reading, exact durations, and `fat_options()`, the computer's own clock for the times a FAT volume writes. |
| `src-tauri/src/core/cloneplan.rs` | The read-only plan of "Clone to a new SD card": from a source scan, a destination (a card's identity, an image file, a size) and the selection it builds one JSON: the eight categories with sizes, items and details, the three layouts (A partition-based emuMMC, B file-based emuMMC, C files only) with what each carries and its fit (needed, free, over by, reason, what to leave out), the refusals, `executable` and the `plan_hash`. Pure: nothing is read or written here. |
| `src-tauri/src/core/clonescan.rs` | Read-only inventory of a clone's source (`card:LABEL`, a folder, or a disk image with an MBR and a FAT32 partition): one streaming walk that sorts every file into a category by folder role, tallies bytes and FAT32 cluster costs, finds the emuMMC (partition or file based) and the games' content files, and reads the firmware, games and saves of the emuMMC with the keys. The FAT library is wrapped so nothing can be written through it; bounded memory, progress, cancellation. |
| `src-tauri/src/core/config.rs` | Workspace configuration, path resolution, and managed configuration-file helpers. |
| `src-tauri/src/core/contents.rs` | Inventory, compatibility audit and reversible quarantine of `atmosphere/contents`. |
| `src-tauri/src/core/deltaapply.rs` | Applies a delta file (built by `install --delta-out`) to a card, or undoes it: every gate before the first byte, the undo file first, the write, the read-back; also the range hashing behind `device-hash`. |
| `src-tauri/src/core/fatraw.rs` | Raw FAT32 directory access for the one thing the FAT library cannot do: set the archive bit. |
| `src-tauri/src/core/filebased.rs` | Applies a delta to an emuMMC kept as files on the card's FAT partition (Hekate's file-based emuMMC) through the card's normal mount, with no administrator rights: the same gates and `deltaapply::apply_delta` as the partition writer (label never the main card's, a USB disk, mounted, the emuMMC files exactly the set the delta was built for, every range holding the old bytes, an undo file first, read-back), and `apply_to_set` for a copy of the files. |
| `src-tauri/src/core/finishjournal.rs` | The finish journal: remembers the changes whose second half runs AFTER the delta was applied. |
| `src-tauri/src/core/firmware.rs` | Firmware catalog and comparison helpers shared by the CLI and GUI backends (each release carries GitHub's digest and size); the catalog never lists key files. |
| `src-tauri/src/core/emmcbackup.rs` | Backups of an emuMMC: the image (one raw file, 16 MiB, BOOT0, BOOT1, the GPP), its record (`<image>.manifest.json`: format, id, created, app version, reason, the source card's disk signature, volume serial, size and emuMMC partition, the console code and where the keys came from, the emuMMC kind and size, the firmware, the image's SHA-256 and size, `verified_at`, `check_failed_at`), the checksum file, the single-pass copy that hashes while it writes to `<name>.img.part` and deletes it on a stop, the read-back, the 15 GiB free-space rule and the time estimate, and the guards of a restore (`classify_identity`: match, different card, different console, unknown; `classify_layout`: ok, missing, size differs, type differs) with their plain sentences and refusals. Pure functions and file work; nothing here finds a card or writes one. |
| `src-tauri/src/core/api/backups.rs` | The engine behind the Backups screen, a child of `core::api`: `emummc_backups` (the repository with each record, whether it was read back and whether it is of the named card), `emummc_backup_plan`, `emummc_backup`, `emummc_backup_verify`, `emummc_backup_record`, the card's identity read (the first sectors, never a key) and the console code, and the `RestoreGuard` that `emummc_restore` shows and enforces. Tests with generated images and fake cards. |
| `src-tauri/src/core/api/appstore.rs` | The engine behind the Storage panel, a child of `core::api`: where the app's folders are (the same functions the rest of the engine uses), `storage_status`, `storage_plan`, `storage_free` (holds the operation lock, plans again and needs the plan hash) and `storage_settings`, and `storage_auto`, the once-a-day run at start. Turns the engine's three-part refusals into the one error every face returns. Never touches a card or a key. |
| `src-tauri/src/core/api/ownfiles.rs` | The engine behind the "Your own files" tile, a child of `core::api`: `own_files_status`, `own_files_plan`, `own_files_apply` (plans again, refuses when the folder or the card is not as it was when the plan was made, resumes a stopped run), `own_files_undo` (only runs this feature made), `own_files_save_plan` and `own_files_save` (the other direction, only ever writes the folder). The folder is the one in Settings unless a request names another. |
| `src-tauri/src/core/emmcfw.rs` | Offline firmware install into a card's emuMMC through the delta writer: the read-only plan (installed and target version, boot image packages discovered from the emuMMC), the delta build (the proven `fwinstall::apply_on` writes run on a copy-on-write overlay whose window is BOOT0 to the end of the GPP) and the read-back verification. |
| `src-tauri/src/core/emmcrestore.rs` | Puts a card's emuMMC back from a backup image of its partition through the delta writer: the partition window from the card's MBR (a card whose emuMMC is files uses its joined files, with the image read 16 MiB in), the read-only streaming comparison (two reader threads, 4 MiB chunks, the whole image hashed on the way) merged into ranges (`RangeBuilder`), the image's `.sha256` check, the plan hash, the delta build (the image's bytes, the card's old hashes) and the read-back that compares every written range with the image. |
| `src-tauri/src/core/fwinstall.rs` | Offline firmware install into an emuMMC: planning (`analyze`, `discover_boot_titles`) and the writes (`apply` on an image copy, `apply_on` on any device handle such as an overlay). |
| `src-tauri/src/core/fwverdict.rs` | The firmware version type and the plain verdict for a card (up to date, update ready, stay on, folder missing, unknown), a pure function with no version list. |
| `src-tauri/src/core/gamelibrary.rs` | The game library as people see it, read-only: groups the saved index into one entry per GAME (base, newest update, every extra, files and folders, names from the Control content or a plain stand-in built from the title id, never a file name), light rows with state tags and a card comparison (new to the card, update ready, extras to add, newer on the card than in the library, why it cannot be added), search, filters with live counts, sort, grouping and paging (`library_list`), one game part by part (`library_game`), the choice resolved to packages (`library_select`) and the folder status with counts from the saved index, the size of its files, the free space of its drive and whether it changed since (`library_folders`). |
| `src-tauri/src/core/gamescheck.rs` | The full integrity check of the installed games ("Check my games", `games_check`), read-only: every content file of every game (base, update, add-on) is streamed in 1 MiB steps from the memory card (NAX0 decrypted with the card's own keys, split folders too: `CardStore`) or the console storage inside the emuMMC (the USER partition's FAT: `FatStore`) and judged by its header (cannot be opened: `unreadable`, never "damaged"), its existence (`missing`: the game is `incomplete`), the SHA-256 of the plain NCA against its content id and its length (`does_not_match`, `wrong_size`: the game is `damaged`). Uses the inventory and the two content scans Card health makes; archived games are `archived` and skipped; games in the console's own storage are `not_checked` in three plain parts. Progress is in bytes with a true total, a stop is the `Cancelled` error. `api::games_check` is the adapter. |
| `src-tauri/src/core/healthfiles.rs` | The health check of a card whose games live in the console's own storage, from the card's own files alone: passed checks, a part a game's own list names that is missing, files that do not open, and the checks that could not run (listed apart, never a problem). Offers no fix. |
| `src-tauri/src/core/guard.rs` | The one switch behind "the main card is never written" (a testing lock the owner lifted on 2026-12-03; putting it back is one constant): every write path asks `main_card_write_allowed` and its helpers. |
| `src-tauri/src/core/imagetools.rs` | Verified working copies of emuMMC images and the byte-for-byte comparison of an image with a card's emuMMC partition (`image-copy`, `image-verify`). |
| `src-tauri/src/core/hosts.rs` | Atmosphere hosts-file coverage check shared by the Security Shield and SD preflight. |
| `src-tauri/src/core/ini_parser.rs` | Minimal Switch INI parser and writer used by managed CFW configuration files. |
| `src-tauri/src/core/inimerge.rs` | Merges a user's settings into the INI a new release ships. Operational Notes: the new file is |
| `src-tauri/src/core/install.rs` | Shared commit boundary for staged installs, config defaults, and manifests. |
| `src-tauri/src/core/installer.rs` | Offline install and uninstall of games in the NAND USER partition of an emuMMC image file, and the one-edit cleanup of archived games' leftover entries (`apply_archived_cleanup`). |
| `src-tauri/src/core/installplan.rs` | Read-only install planning: what an offline install of a package into an emuMMC would write, |
| `src-tauri/src/core/keyfile.rs` | Finds the console keys file (`prod.keys`) and reports what it holds, without ever exposing a key. For one card, `resolve_for_card` is the single rule (the environment, the card's own `switch/prod.keys`, the workspace keys folder, `~/.switch`; never another card's) and `card_key_facts` gives where the keys came from and a short console fingerprint (a hash, never a key); counts the entries of a `title.keys` beside it. |
| `src-tauri/src/core/lab.rs` | Hardware-lab tooling in Rust: a read-only "light snapshot" of a test card (`lab-capture`) and a |
| `src-tauri/src/core/labemummc.rs` | A generated file-based emuMMC and the steps of the lab scenario `emummc-files`: a small valid NAND (GPT, BIS-encrypted FAT32 SYSTEM and USER, generated keys) cut into BOOT0, BOOT1 and 4 MiB parts with a Hekate-style `emummc.ini`; discovery, the readers through the files against the same NAND as one image, a set with a gap or a wrong-size part refused, a delta built on the files and applied by the file writer, read back and undone byte for byte, a restore from a backup image onto a copy. |
| `src-tauri/src/core/labengine.rs` | The one interface the lab fixtures and scenarios use to make a card current (plan, build, apply, verify, undo): `FakeEngine` (a generated card, the fake sources, the care engine called directly) and `RealEngine` (a real test card, the same API functions the app calls); writes only through `api::lab_apply` and `api::lab_undo`. |
| `src-tauri/src/core/labfake.rs` | The deterministic fake world of the lab scenarios: `FakeSources` (releases and downloads with no network, shared with the care tests), the generated Switch-card-shaped folder with its marker, the fake app `labpad`, a small valid fake system update (names are the start of each file's own SHA-256) served as the firmware source's newest release, the fake Atmosphere and Hekate releases, and the removal of generated folders only. `CardAge::Tidy` adds sys-patch, old signature patches next to a person's own patch and a small file-based emuMMC with empty hash folders (the `care-tidy` lab). |
| `src-tauri/src/core/labfiles.rs` | File-level lab manifests: every file of a card folder with size and SHA-256 and every folder, sorted and deterministic (console data left out, key files listed by size and never read), and the comparison of two manifests (added, removed, changed). |
| `src-tauri/src/core/labfixture.rs` | Lab fixtures and the lab journal: the older-build state of an app, a file changed after its install, and `clean`, which puts back exactly what the lab made and checks the card against the baseline manifest. Fixtures are ordinary care runs. |
| `src-tauri/src/core/labrun.rs` | The scenario runner: `care-install`, `care-replace`, `care-refuse-changed`, `care-nothing-to-do`, `care-themes`, `care-set-up`, `boot-menu`, `care-firmware` and `care-interrupt` (and `emummc-files`, which makes its own generated files) as numbered PASS or FAIL steps with a JSON report, on a generated card with the fake sources or on a real test card. |
| `src-tauri/src/core/library.rs` | Multi-source package library (a scan can be limited to one folder with `ScanOptions.only_source`; each folder is marked with when and how it looked when it was last looked through, `FolderMark`, which gives the cheap `changed` hint): an on-disk index of every game package below one or more folders (each folder has a `purpose`; only `games` folders are scanned), the scan that STREAMS (`found` counts and `discovered` items per event, a short friendly name instead of a path, the walk reports files seen) and reads each game's name, maker, version label and artwork once from its Control content (`IndexedControl`, a sidecar of the index that does not change its format), and the planner against an emuMMC. |
| `src-tauri/src/core/libraryfolders.rs` | The folder manager's engine: what is inside one games folder from the saved index alone (`library_folder_contents`: rows grouped by game with name, ids, version, kind, size, file and place, filters, words, sort, paging, totals, and a plain reason code for every file the scan could not identify), a folder's answer within three seconds (`probe_sources`: reachable, fingerprint, free space), opening a REGISTERED folder in the file manager by its label and never by a path (`library_folder_open`) and renaming a folder everywhere the app keeps its label (`library_folder_rename`: the list, the saved index and the look-through mark). |
| `src-tauri/src/core/manifest.rs` | Persistent package manifest with durable writes and rollback-friendly updates. |
| `src-tauri/src/core/mcp.rs` | A Model Context Protocol server (stdio transport) over the console-content API. |
| `src-tauri/src/core/mod.rs` | Core services for safe workspace management, downloads, transport, and diagnostics. |
| `src-tauri/src/core/moveplan.rs` | Read-only plan of a move between console storage and the memory card (an archived game has nothing to move and is refused). |
| `src-tauri/src/core/mover.rs` | Moves an installed application between the console storage (NAND USER) and the memory card, the |
| `src-tauri/src/core/nand.rs` | Read-only Horizon NAND reader (GPT, BIS, FAT of SYSTEM and USER, firmware version, content database) over any `NandStore` through `SplitImage`. |
| `src-tauri/src/core/nandstore.rs` | Where an emuMMC's NAND bytes live, behind one interface (`NandStore`): a raw partition, the split part files of a file-based emuMMC (BOOT0, BOOT1 and numbered parts; the segment is the length of part `00`, every part but the last must equal it, no gap, BOOT files 4 MiB), a single image file and a read-only per-partition backup set; discovery of the layout from `emuMMC/emummc.ini` and the `file_based` / `raw_based` markers (never from folder names), with the Nintendo folder each emuMMC is paired with. |
| `src-tauri/src/core/namesdb.rs` | The Game names database as a feature of its own: when and how the public name and picture list (`blawar/titledb` `US.en.json`, about 26 MB on the wire) is fetched. Status (entries, dates, the two switches, whether a look is due, never touching the network), `update` (one conditional request; a new list is parsed and checked before it atomically replaces the old copy; offline keeps the copy), the automatic look (`keep_up_to_date`, default on: once a day when the app starts, an hour after a failed look) and picture fetching (`fetch_pictures`, default off: only for games the card has no picture for, only from the one image host, once, kept as `known/<title id>.jpg`). Settings live in `names-db.json`. |
| `src-tauri/src/core/ncmdb.rs` | Content meta database (`/save/8000000000000120`) records, generated from a firmware package. |
| `src-tauri/src/core/ncz.rs` | Streaming reader for NCZ files (the compressed NCAs inside NSZ and XCZ packages) and content-id |
| `src-tauri/src/core/nro_scanner.rs` | Nintendo Switch NRO metadata and icon scanner for local homebrew discovery. |
| `src-tauri/src/core/nspfile.rs` | Read-only inspector for Switch packages: NSP (PFS0), XCI (HFS0 partitions) and their |
| `src-tauri/src/core/nspwrite.rs` | Creates NSP packages from the titles installed in an emuMMC (read-only on the card). |
| `src-tauri/src/core/overlay.rs` | Copy-on-write overlay over a device or image, and the DELTA file it exports. |
| `src-tauri/src/core/ovlcheck.rs` | Read-only check of Switch overlays (`.ovl`) and homebrew (`.nro`) for Atmosphere 1.10+ support. |
| `src-tauri/src/core/ownfiles.rs` | "Your own files": the folder you keep (themes, scripts, boot pictures, a payload, an app's own marker) set against a card. `scan` reads the folder and tells what each file is from its content (Yaz0 or SARC for a theme, `BM` for a boot picture, `NRO0` for an app, text starting `#REQUIRE` for a TegraExplorer script), places it where it belongs (`Themes/` is the card's `themes/`, spelling matched without regard to case) and leaves out, in three parts, anything that is not safe to place (symlinks, mislabelled files, the boot menu's own file, keys, anything outside the allowed places). `compare` says same, missing or different per file; `make_plan` puts only what is missing (and, only when asked, the files that differ, each saved first); `plan_hash` (`own-…`), the saved plan, `build_stage` (copies from the folder, hashes again, refuses a file changed since the plan) and `verify` (read-back). The other direction, `save_compare` and `save_apply`, copies files from a card into the folder and never replaces one. Writes a card only through the care writer. Tests with temporary folders, byte for byte through apply and undo. |
| `src-tauri/src/core/payload.rs` | Payload output and mirror-path handling for SD and Boot Bin destinations. |
| `src-tauri/src/core/preflight.rs` | Read-only Switch SD card preflight: tells a blank card from a working CFW card and reports |
| `src-tauri/src/core/queue.rs` | A persistent, resumable work queue for installing, updating and removing games. |
| `src-tauri/src/core/savefs.rs` | Switch save container (`DISF`) reader and committer, for system saves such as the content |
| `src-tauri/src/core/sdbackup.rs` | Verified folder backup of a Switch SD card. Operational Notes: the card is only read. The |
| `src-tauri/src/core/sdinstall.rs` | Install to and uninstall from the SD card side of an emuMMC (storage id 5). |
| `src-tauri/src/core/selfupdate.rs` | Self-update from GitHub releases for all three faces: latest-release check (injected source), version compare, platform asset choice (`assets`, the one place the names live), SHA-256 checks against `SHA256SUMS` and the asset's `.sha256`, staged replacement with the old program parked for rollback, package-managed and read-only installs refused. |
| `src-tauri/src/core/setup.rs` | The read-only report behind the first-run setup (cards by label with the main card read-only, key files found with counts only, folders, sources, which steps are already satisfied) and the one thing setup creates: an empty owner-only keys folder. |
| `src-tauri/src/core/sdstorage.rs` | The SD-card side of an installed title: the console-specific NAX0 encryption of the files under |
| `src-tauri/src/core/ssh_tests.rs` | Offline SSH boundary tests; run `cargo test --lib core::ssh`. |
| `src-tauri/src/core/ssh.rs` | SSH/SFTP transport. It has no caller since the SSH commands and the SSH remote update were removed (2026-12-02); it stays until the `ssh2` dependency is dropped with a lockfile change (the Switch remote will be FTP). |
| `src-tauri/src/core/storage.rs` | Cross-platform removable-storage discovery and safe OS integration helpers. |
| `src-tauri/src/core/sysmodules.rs` | Sysmodule installation and toggle helpers. |
| `src-tauri/src/core/sysnand.rs` | The games of a card whose games live in the console's own storage, read from `Nintendo/Contents` alone with the keys file's SD seed (proved by each file's header MAC): the real size of every file, the title, update and extras from each Meta NCA's content list, names and icons through the usual Control read; an honest reason when the seed is missing or does not open the files. Read-only. |
| `src-tauri/src/core/titleinfo.rs` | Names, publishers, display versions and icons of installed titles and packages (read-only); an archived game's name and icon come from the console's own view cache (save `8000000000000041`). What each console's Control said (its `control.nacp`) is kept per console code (`IconCache::with_names`) so the next look needs no decryption. |
| `src-tauri/src/core/titlenames.rs` | The parts of each game (base, update and one row per extra with number, id, version, size, state) and the names of extras, read-only: the optional public title list (`blawar/titledb`, cached and looked at again after a day, conditional requests; fetched by `core/namesdb.rs`) and library file names; the card stores no names for extras. |
| `src-tauri/src/core/titleops.rs` | Record-level edits for installing and removing games, as pure functions over file contents. |
| `src-tauri/src/core/titles.rs` | Read-only inventory of the games installed in an emuMMC (or any NAND image); decides which records are hollow (no content, not in the content database) and which applications are archived (every record hollow); a hollow update or extra of a game that has content is an archived part. |
| `src-tauri/src/core/transaction.rs` | Durable, reversible file replacement for CFW installs and custom overrides. |
| `src-tauri/src/core/uninstallplan.rs` | Read-only uninstall planning: what removing a game, an update or DLC from an emuMMC touches; an archived game is planned as one leftover-entry removal. |
| `src-tauri/src/core/userdata.rs` | Where the app keeps its files (portable beside the program, else the per-user app-data folder), the reviewed public configs and starter sources compiled into the program, seeding of a missing data folder (never overwriting a changed file; an untouched copy of an older reviewed starter list is replaced), and the starter-source lookup. |
| `src-tauri/src/core/utils.rs` | Shared retry, atomic-write, path-containment, and safe-delete primitives. |
| `src-tauri/src/core/careapps.rs` | The apps of one card, read-only: the app files under `switch/` (name and version read from each file's own NACP) and the boot payloads in `bootloader/payloads/` (found by file name only, kind `payload`, version never readable from the file), the card's records, libget's records and background modules, compared with the catalogue or the app's own latest release into `current`, `behind`, `not_installed`, `different`, `version_unknown`, `latest_unknown`, `ahead` or `by_hand`, each with a plain reason, an origin and the icon to ask for. A module the store lists as another GitHub project takes its newest version from its own release (`AppEntry::store_lists_another_project`). |
| `src-tauri/src/core/catalog.rs` | The app catalogue reader (pure): the Homebrew App Store's `repo.json`, a tolerant version comparer that never claims "newer" without proof, the starter list with emoji removed, the merge of both by canonical id (one row, several origins), and the searched, filtered, paged rows of `catalog_list`. `AppEntry::store_lists_another_project` and `title_ids`. |

### `src-tauri/src/core/downloader`

| File | What it does |
| --- | --- |
| `src-tauri/src/core/downloader/mod.rs` | Core downloading, github scraping, and local file stream extract mechanisms. |
| `src-tauri/src/core/downloader/models.rs` | Data models representing Switch SD packages, update sources, release assets, and metadata. |

### `src-tauri/src/core/mover`

| File | What it does |
| --- | --- |
| `src-tauri/src/core/mover/tests.rs` | Tests of the move engine against an in-memory world: every step is cut at every possible |

### `src-tauri/src/core/savefs`

| File | What it does |
| --- | --- |
| `src-tauri/src/core/savefs/edit.rs` | Save container editor: in-place writes, any-length replacement, file and directory creation and |

### `src-tauri/src/core/transaction`

| File | What it does |
| --- | --- |
| `src-tauri/src/core/transaction/journal.rs` | Durable install recovery metadata. Used internally by FileTransaction. |

### `src-tauri/src/platform`

| File | What it does |
| --- | --- |
| `src-tauri/src/platform/elevate.rs` | Asking the operating system for administrator rights for the one card-write step: method choice, quoting, the root-owned helper route, files created as the invoking user. |
| `src-tauri/src/platform/helper.rs` | The one-time passwordless card-write helper for Linux: `helper-install`, `helper-uninstall`, `helper-status` (root-owned copy of the program, validated sudoers drop-in, udev read rule); whether the installed copy is current is decided by the protocol it reports (`helperproto`), never by comparing builds or file times. |
| `src-tauri/src/platform/helperproto.rs` | The card helper protocol: `PROTOCOL_VERSION`, the oldest helper protocol this program needs, the exact entry points (`VERBS`), what a copy reports through `helper-protocol`, the one `judge` rule (current, or needs reinstall with a plain reason) and the timed question put to the installed copy. |
| `src-tauri/src/platform/linux.rs` | Linux disk enumeration without `lsblk`: topology from sysfs, labels / filesystem / partition type |
| `src-tauri/src/platform/macos.rs` | macOS disk enumeration through `diskutil ... -plist` (a system tool, always present), with a small |
| `src-tauri/src/platform/mod.rs` | The one platform boundary of the project: finding cards and writing to them, on Linux, Windows and |
| `src-tauri/src/platform/rawio.rs` | Opening devices: read-only access for hashing and identity checks, and the single guarded write. |
| `src-tauri/src/platform/windows.rs` | Windows disk enumeration, raw access and elevation through the Win32 APIs. |

### `src-tauri/tests`

| File | What it does |
| --- | --- |
| `src-tauri/tests/cli_contract.rs` | The command-line contract on the real binary: exit codes 0, 1 and 2 and the three-part error for old and new commands, the lab commands on generated cards, and the MCP server over standard input and output; nothing writes a real card. |
| `src-tauri/tests/repo_policy.rs` | Repository policy guard (runs in `cargo test --all-targets`, so in CI and in scripts/Run-Tests.ps1): no Python, scripts only for building, the architecture index, the one main-card guard, the care and lab writers, and the secret and privacy scan. |

### `src/api`

| File | What it does |
| --- | --- |
| `src/api/api.test.ts` | Tests for the front-end API layer and adapter selection. |
| `src/api/healthFixMap.test.ts` | Tests for the engine's `fix_kind`, `fix_ids` and the card's removable empty folders as the screens read them (an older engine still offers the console clean-up; an unknown kind offers nothing). |
| `src/api/cloneMap.test.ts` | Tests for the clone plan mapping (engine JSON to the UI model, the request to the engine's field names), the clone errors in three parts, and that the mock engine answers like the real one. |
| `src/api/cloneMap.ts` | Pure mapping for "Clone to a new SD": the engine's `clone-plan` JSON to the UI model, and the UI request to the engine's `ClonePlanRequest` (`to`, `to_size`, `skip_game`, `skip_folder`, `keep`); the engine's own plain sentences pass through as written. |
| `src/api/cloneMock.ts` | The mock engine of the clone plan: answers like `clone-plan` for the demo cards (a 512 GB card with an emuMMC, categories, games and folders, the three layouts, fit and what to leave out, the main-card refusals) so the screen can be looked at without hardware. Plans only; writes nothing. |
| `src/api/checkMap.ts` | Pure mapping for Check my games: the engine's `games-check` JSON (snake_case) to the UI model (storage words, unknown status, kind and reason fall back safely, unchecked ids), and `withCheckBytes`, which gives the `check` progress stage the byte counts the progress panel reads. |
| `src/api/mockGamesCheck.ts` | The mock engine of Check my games: a card with one damaged extra and one incomplete game (or all good), archived games listed as such, and the paced progress events. Read-only, like the real check. |
| `src/api/realApi.check.test.ts` | The real adapter's `checkGames` against a scripted Tauri `invoke`: the command and its arguments, the mapped result, the byte progress, a stop that rejects as Cancelled, and that the answer is never cached. |
| `src/api/errors.ts` | The error codes of docs/API_SURFACE.md, in one list so a test can prove every one is mapped. |
| `src/api/folderPicker.ts` | Asks the user for a folder: the native dialog inside the app, a fixed demo folder in the browser/mock. |
| `src/api/devTauriShim.ts` | Development only (`?mock=1` on the dev server): demo answers for the Tauri commands that Settings and the first-run setup call. |
| `src/api/format.ts` | Small formatting helpers shared by screens; no jargon, no hidden rounding surprises. |
| `src/api/gamesApi.ts` | The typed Games API contract the screens call, with the provider and hooks. It never imports the mock engine, so the installed app does not carry it. |
| `src/api/libraryKeys.ts` | The key a library selection is remembered under between `librarySelect` and `checkSpace` / `planAdd` (the ids the Add games step ticks). |
| `src/api/libraryMap.test.ts` | Tests for the library mapping: folders, rows, nameless games, parts, the selection and the scan's progress events (a sentence, never a path). |
| `src/api/libraryMap.ts` | Pure mapping of the engine's game library JSON (`library_folders`, `library_folder_contents`, `library_list`, `library_game`, `library_select`, the scan's progress events) to the screens' shapes. |
| `src/api/previewApi.ts` | The engine for the browser preview and `?mock=1`: the mock engine with the demo scenarios the address can ask for (`&library=empty`, `&library=unscanned`, `&library=old`, `&care=mixed`, `&backups=none` ...). Loaded on demand by `main.tsx`. |
| `src/api/mockApi.ts` | In-memory engine used by tests, `?mock=1` and browser development. Behaves like the real one: plans, refusals, undo. |
| `src/api/mockData.ts` | Deterministic, realistic demo data for the mock engine: 40 games (and one with 6 extras, some named, one archived, and one with 99), cards, sources, health findings. |
| `src/api/mockLibrary.test.ts` | Tests for the mock game library: 500+ games, filter counts equal to what each filter lists, streaming order, cancelling, folders, parts and choices. |
| `src/api/mockLibrary.ts` | A made-up game library for the mock engine (500+ games, updates, extras, two folders, a damaged game, a duplicate, an orphan update, a card that holds some): answers the library list, one game and the selection the way `core/gamelibrary.rs` does. `buildReinstallLibrary` adds the files of two archived parts of games on the test card (they answer `libraryGame` and `librarySelect` only), so "Install again" can be tried. |
| `src/api/mockArchived.ts` | The mock engine's archived games joined with the game folders: what the console remembers of each (update, add-ons, which storage) and one library case each (complete, only some add-ons, an older update, damaged, a folder that cannot be reached, only an update, not there). `withOffline` lets a test choose which folders do not answer. |
| `src/api/mockFolderContents.test.ts` | Tests for the made-up folder contents: counts, a game's rows kept together, filters and words with totals that follow, sort and paging. |
| `src/api/mockFolderContents.ts` | What is inside a made-up games folder for the folder manager's Contents window (rows per game, three files nobody could identify, free space per drive); answers `libraryFolderContents` the way `core/libraryfolders.rs` does. |
| `src/api/mockLoading.ts` | Scripted "what a real scan reports" for the mock engine (card read, library scan, update check): progress, running counts and discoveries, paced in the browser preview and finished at once in tests. |
| `src/api/partLabel.ts` | The words for one part of a game: an extra's name or its plain stand-in ("Extra 3 (…b003)"), the one-line label used in plans, and where a name came from. |
| `src/api/mockLoading.test.ts` | Tests for the scripted scans and for `subscribeProgress` on the mock engine. |
| `src/api/dataStore.ts` | The one small cache every screen reads through (no dependency): answers kept per card and slice, in-flight de-duplication, freshness limits, exact invalidation, no stale answer stored after a change, and cards appearing or vanishing. |
| `src/api/dataStore.test.ts` | Tests for the store: one read for many askers, freshness with an injected clock, exact invalidation, a read started before a change never stored, a card plugged or unplugged. |
| `src/api/cachedApi.ts` | Wraps any engine (real or mock) so every screen shares one picture of the cards and the library: what is kept and for how long, which write forgets which slices (a games change leaves the care status and the library alone; a homebrew or firmware change leaves the games alone), `peek` (draw what is stored at once) and `fresh` (the person pressed Look again). |
| `src/api/cachedApi.test.ts` | Tests for the cached engine: one read for the same question, Look again reads once, the exact slices each write forgets, the library read live during a look-through, the plan asked again only when a folder is said to have changed. |
| `src/api/callCount.ts` | Counts the calls that reach an engine by method name (the tests that pin "switching screens asks nothing again" and the preview's `?mock=1&calls=1` counter on `window.__engineCalls`). |
| `src/api/realApi.test.ts` | The real adapter against a scripted Tauri `invoke`: command names, camelCase arguments, confirm tokens, order of steps. |
| `src/api/realApi.library.test.ts` | The real adapter's game library methods against a scripted Tauri `invoke`: saved folder counts, the streaming scan's events, the list, the fallback without a card and the selection keys the add flow takes. |
| `src/api/realApi.ts` | Real adapter: maps every Games API call to Tauri commands, in the plan, build, apply, finish order. |
| `src/api/realFolders.test.ts` | The folder manager's calls against a scripted `call`: the exact commands and arguments (a label, never a path) and the engine's folder and contents JSON as the screens' shapes. |
| `src/api/realFolders.ts` | The folder manager's three engine calls (`cmd_games_library_folder_contents`, `_open`, `_rename`) as adapter methods, built from the adapter's own `call` and spread into it. |
| `src/api/realMap.ts` | Pure mapping of engine results to the GUI view models in plain words. |
| `src/api/setupApi.test.ts` | Tests for the setup report's mapping (counts and flags only), the setup controller's commands and the sources and setup error mapping. |
| `src/api/setupApi.ts` | The first-run setup's door to the engine: the `cmd_setup_status` report as camelCase types, the controller that applies a chosen folder through `cmd_set_paths` and makes the private keys folder. |
| `src/api/types.ts` | Shared view-model types of the Games GUI. |
| `src/api/careTypes.ts` | The TypeScript shapes of the card-care JSON (`care_cards`, `care_status`, `icon_get`): the engine's own states and codes, read directly by My SD. |
| `src/api/bootTypes.ts` | The TypeScript shapes of the boot menu JSON (`boot_menu_status`, `boot_menu_plan`, `boot_menu_apply`, `boot_menu_undo`): entries, templates, findings in three parts, changes (flat `action` and arguments), the plan and the read-back. |
| `src/api/ownTypes.ts` | The TypeScript shapes of the own files JSON (`own_files_status`, `own_files_plan`, `own_files_apply`, `own_files_save_plan`, `own_files_save`): the rows, groups by kind, files left out in three parts, counts, the apply and the read-back. |
| `src/api/storageTypes.ts` | The TypeScript shapes of the storage JSON: items with sizes, saved copies with `keep` and `why_kept`, the plan, the outcome and the retention settings. |
| `src/api/storageMap.ts` | The engine's snake_case storage JSON as the screens use it (status, plan, outcome, settings). Nothing is worked out here. |
| `src/api/gameStream.test.ts` | Tests for the staged games read: rows before names, names only fill in, no duplicates, settling against the final list. |
| `src/api/gameStream.ts` | Folds the engine's staged games read (the console's list, each name, the remembered names) into rows a screen can draw before the final list exists; stand-in names, never "Unnamed". |
| `src/api/mockCare.ts` | Made-up card-care answers for the mock engine: four cards, the status of each in the engine's JSON shape, scripted progress and small drawn icons. |
| `src/api/mockBoot.ts` | Made-up boot menus for the mock engine: four entries on the demo card, and a small copy of the engine's rules (an emuMMC entry needs an emuMMC, the original firmware is never the default, the last entry stays, a waiting time of 0 is refused, the default follows its entry) with plan, apply and undo. |
| `src/api/mockOwn.ts` | A made-up folder of your own files for the mock engine and the browser preview: some already on the demo card, one that differs, one missing; apply, undo and the other direction change the mock card so every screen can be walked through. |
| `src/api/mockStorage.ts` | Made-up storage for the mock engine: what the app keeps with sizes and a small copy of the engine's rules (a plan names exactly what goes, the hash must match, the newest copy of every card stays, the backups are never freed). |
| `src/api/backupTypes.ts` | The TypeScript shapes of the Backups JSON (`emummc_backups`, `emummc_backup_plan`, `emummc_backup`, `emummc_backup_verify`, `emummc_backup_record`, `emummc_restore`): the repository with each backup's record, the plan, the result, the restore's plan with its guard (who the backup came from, what a write needs) and the stronger confirmation. |
| `src/api/mockBackups.ts` | Made-up answers for the Backups screen on the mock engine: a repository that changes when a backup is made, checked or given a record (a backup of this emuMMC that was read back, one never checked, one from another console, one with no record), the plan and the work of a backup, and the restore's comparison with its guard and the three-part refusals of a layout that does not fit. |
| `src/api/format.test.ts` | Tests for the clock and the "about N minutes left" guess of the long jobs (no guess before the numbers can be trusted, whole minutes rounded up). |
| `src/api/mockHealthFixes.ts` | The mock engine's side of the Card health fixes: the memory card's empty folders and the old signature patches (the care plan's `tidy`), the findings that carry them, and the health report as the card is after a tidy-up or its Undo. |
| `src/api/mockCareChange.ts` | Made-up answers for making a card current on the mock engine: a plan in the engine's JSON, the staged progress and the result. |

### `src/components`

| File | What it does |
| --- | --- |
| `src/components/setupFixtures.test-support.ts` | Test support for the setup screens: a believable setup report and a fake controller (fake folders and counts, never a key). |
| `src/components/SetupModal.test.tsx` | Tests for the live setup: satisfied steps skipped, each choice applied at once, keys as counts only, Back and Skip on every step, errors in three parts. |
| `src/components/SetupModal.tsx` | The live first-run setup as ONE checklist window (card, keys, folders, sources): each line a check and one sentence, the first unfinished line open, the rest "Set up"/"Change"; applies each choice as it is made; one filled button that is always the next thing (Use the picked card, then Look at my card); a folder is the quiet alternative for the card; re-runnable from Settings. |
| `src/components/StarterChoices.tsx` | The three ways to begin with sources (starter set, import, empty) with the result shown after and a failure shown in three parts; shared by the dialog and the setup. |
| `src/components/ui.tsx` | Shared page chrome: PageHeader (with the heading level a workspace sets), the theme choice control and the path value. `PageHeader` draws the page bar at level 1. |

### `src/components/shell`

| File | What it does |
| --- | --- |
| `src/components/shell/ShellSlots.tsx` | The two places the app frame offers to screens (the fixed page bar and the status bar's activity area) as a context, and `useInShell` (is there a frame around this screen). |
| `src/components/shell/PageBar.tsx` | The page bar: the page's one h1, one context line, the view switch and the actions; drawn into the frame's fixed bar, or where it is written when there is no frame. |
| `src/components/shell/ViewSwitch.tsx` | A segmented control that is a real tab list (arrow keys, Home and End; the first tab keeps the tab stop when none is chosen); used for the Games views. |
| `src/components/shell/statusModel.ts` | What the status bar says, as plain functions: the store keys of a card's newest look, the age of the read, whether the online sources were asked, the card's room and the background work. No engine call. |
| `src/components/shell/StatusBar.tsx` | The status bar under the whole window: the card and its room, when it was read, the online-sources state, the activity area the loading strip docks into, and what runs in the background or "Ready". |
| `src/components/shell/index.ts` | The shell's exports. |
| `src/components/shell/shell.test.tsx` | Tests for the frame: the page bar inline and in the fixed bar, the view switch keys, the status facts against a real cached read, the status bar (and that it calls no engine command), the docked loading strip, the whole-tile press, and the app frame with Game names in Settings. |

### `src/components/kit`

| File | What it does |
| --- | --- |
| `src/components/kit/basics.tsx` | Small building blocks: Badge, StorageChip, GameArt (the game's own icon, or the generated tile of `artTile.tsx`), EmptyState, Term (glossary tooltip). |
| `src/components/kit/artTile.tsx` | The generated tile for a picture-less game, app or boot entry: a stable colour from the name (FNV hash into the six coloured series tokens), its first letter or a glyph, no network and no colour literal. |
| `src/components/kit/Button.tsx` | The button hierarchy: primary (the one filled next step), secondary, quiet and danger, in small, normal and large; a label is a short verb and never wraps, and a busy button keeps its label. |
| `src/components/kit/StatusPill.tsx` | The status pill (words and a mark, in good, accent, warn, danger or neutral) and the version chip "1.12.1 -> 1.12.2" (read aloud as "from to to"). |
| `src/components/kit/Care.tsx` | Shared pieces of the card-care screens: the screen head, a list section with its count, the icon tile, stat grid, the three-part message and the timeline of changes. `ScreenHead` draws the page bar. |
| `src/components/kit/Settings.tsx` | The grouped settings card, a setting row (label and hint, control on the right) and the theme picker (System, Light, Dark as three live previews). |
| `src/styles/art.css` | The generated tile for a game, an app or a boot entry with no picture of its own (a gradient from one of the six coloured series tokens, chosen by the name, with the first letter or a glyph; light, dark and forced colours) and the designed empty state. |
| `src/styles/kit-extras.css` | Phase B kit styles: compact summary panel, danger mood, icon tile, three-part message, timeline, finding cards, space card, clone step numbers, the Games toolbar and chips, onboarding hero. |
| `src/views/games/healthFixes.test.tsx` | Tests for the Card health fixes against the mock engine: one secondary button per fixable finding (four kinds), review before anything is written, apply, Undo, the finding gone on the next read, the three-part refusal, no button on a look-only card, and the true sentence about folders no fix covers. |
| `src/views/games/truthFixes.test.tsx` | Tests for one set of empty-folder numbers on Make room and Card health (the engine's real count, never the length of the capped sample; the sentence when only some are removed; the action on the Leftovers row) and for the Make room action bar that never moves when a game is ticked. |
| `src/views/games/sysnandCard.test.tsx` | Tests for a card shaped like the owner's SWITCH2 (games in the console's own storage): the one sentence on top, real sizes and an honest "name not known yet", no move or removal or selecting or Update tab, Make room with nothing to remove, Card health that lists what passed and keeps what could not run apart (never a problem), the refusals in the mock engine. |
| `src/views/games/careScreens.test.ts` | Tests for the pure parts of Make room (what the ideas free) and Card health (how findings split into three numbers). |
| `src/views/HelpView.test.tsx` | Tests for Help: the Activity filter keeps one kind of line in order, the chips carry counts, and an empty list says so. |
| `src/components/kit/Panels.tsx` | The panels of a card screen: the summary panel coloured by mood (behind, current, attention, danger, neutral; `compact` for Games), the stat tile, the step track, the fold, the filter chips and the mood icon. The stat tile is a real tile: its name is the button stretched over it when it leads to a page (`onOpen`, or a `TileTarget` around it). |
| `src/components/kit/ProgressRing.tsx` | The ring of the progress panel and the check burst (`DoneBurst`, `DoneMark`) that opens a done screen: SVG, segments per step, gradient, no motion of its own. |
| `src/components/kit/ItemRow.tsx` | The item row card: a picture, a name with one line, the version or the change chip, a status pill and one action. |
| `src/components/kit/CardTile.tsx` | The card as an object: a memory card picture inside a capacity ring, its picker, the space in words and the health chip. |
| `src/components/kit/pieces.test.tsx` | Tests for the card-screen pieces: button levels, pills, chips, panels, tiles, the step track, the fold, filter chips, the item row and the card tile. |
| `src/components/kit/Dialogs.tsx` | Accessible modal pieces: focus trap hook, ConfirmDialog (typed-name for destructive actions), the side Drawer (lockable while a job runs) and Modal (the setup's dialog shell). |
| `src/components/kit/Feedback.tsx` | Toasts (they wait while hovered or focused), the three-part error as a designed panel (`ErrorParts`, `ErrorPanel`: a title, then what happened / what is still safe / what to do, each with its own mark) and the UndoBar (what can be undone and a clear Undo). |
| `src/components/kit/GameViews.tsx` | The list rows (default) and picture tiles of My Games, status marks with their legend, and the hand-windowed GameGrid (renders only what is on screen, so 1000+ games stay smooth). |
| `src/components/kit/index.ts` | The kit: friendly, accessible building blocks for every game-management screen (Button, StatusPill, SummaryPanel, StatTile, StepTrack, ItemRow, CardTile and the rest). |
| `src/components/kit/jobModel.ts` | The model of the long-job panel (pure functions and hooks): folds progress events into a track, decides the mode (real counts, numbered steps only, or waiting), the percentage, the steps, speed and time left from real samples only, the screen-reader milestones and a number that never goes backwards. |
| `src/components/kit/jobProgress.test.tsx` | Tests for the long-job panel: the three honest modes, speed and time left only from trusted samples, milestones, a number that only moves forward, and the panel and care strip in the DOM. |
| `src/components/kit/JobPanel.tsx` | The one premium progress panel: a large ring with the percentage, the step or the time so far in its centre, the step name and a line more, the step list, the real numbers, "Keep the card plugged in" and an equal-sized Stop; still and alive, light, dark and high contrast. |
| `src/components/kit/JobProgress.tsx` | The progress of every long job (install, add, update, move, remove, repair): feeds the job's progress events to `jobModel.ts` and draws the shared `JobPanel` with the steps, a safe Stop and "Keep the card plugged in". |
| `src/components/kit/kit.test.tsx` | Tests for the shared component kit. |
| `src/components/kit/PlanReview.tsx` | The "say before" screen: one plain sentence, what changes, space, good-to-know notes, then one primary button. Adding and updating plans show one row per game (its picture, every part with its size, the total); other plans keep one row per line; an optional `where` line says where it goes. |
| `src/components/kit/StepChecklist.tsx` | The one checklist of the kit: a list of independent things as real checkboxes (labelled, keyboard, focus ring, 44 px targets), locked and unavailable rows that say why, a second control and details per row, linked rows without a box, and one fixed Choosing... line that never moves the rows. |
| `src/components/kit/TickBox.tsx` | A checkbox with a 44 px hit area (the native input covers the drawn box): labelled, Space toggles, a half-ticked state for a list header, and a shift-click is reported so a screen can choose a run of rows. Used by Homebrew's Select mode. |
| `src/components/native/ContextMenu.tsx` | The accessible context menu: a portal `menu` with groups, danger and disabled items (a plain reason, still focusable), shortcut hints, arrow, Home, End, letter and Esc keys, focus back on what had it, and `placeMenu`, which keeps it inside the window. |
| `src/components/native/DropLayer.tsx` | Drag and drop onto the window: a calm overlay only for a drop the app can use (game files or a folder), then a window that says what will be added before it is, the existing folder-list call, and a three-part message when the folder cannot be reached. |
| `src/components/native/NativeBehaviours.tsx` | The provider an app mounts once: cancels the browser menu except in text fields, hosts the context menu, swallows the webview reload keys, remembers each screen's scroll position and the window size, and draws the drop layer. |
| `src/components/native/NativeContext.tsx` | The context the menu is reached through (`useContextMenu`); a no-op outside the provider, so screens work in tests and previews. |
| `src/components/native/index.ts` | The public face of the native behaviours folder. |
| `src/components/native/menuModel.ts` | Types for a menu (items, groups, the request with its anchor) and `compactGroups`, which drops what is empty. |
| `src/components/native/native.test.tsx` | Tests for the native behaviours: the menu's keyboard and placement, choosing rows like a file manager, the browser-menu rule, remembered state and the drop overlay against a pretend webview. |
| `src/components/native/useCopy.ts` | Copies text to the clipboard and says so in a toast (or says it could not). |
| `src/components/native/useListSelection.ts` | The one list behaviour hook: roving focus, arrows, Home, End, Space, Ctrl or Cmd and Shift clicks, Ctrl+A, Enter, Delete (asks for the existing review, never removes), Esc and the context menu key, for windowed or plain lists. |
| `src/components/native/usePageRefresh.ts` | Lets a screen register what F5 and Ctrl+R do for it (the same as its Look again button). |
| `src/components/native/useRememberedState.ts` | `useState` that remembers its value under `ssm.ui.<name>.v1`, safe when storage is blocked. |
| `src/lib/nativeDrop.ts` | Sorting dropped paths into game files, folders and the rest (by name, the app has no stat call), the folders to offer, the new folder list, and the Tauri webview drop source (a no-op outside Tauri). |
| `src/lib/nativeDrop.test.ts` | Tests for the drop classification, offered folders, list building and the webview source. |
| `src/lib/nativeKeys.ts` | Shortcut text for a registry entry, to put in a tooltip next to the control it triggers. |
| `src/lib/nativeRefresh.ts` | The stack of screens that answer F5 and Ctrl+R. |
| `src/lib/gamesCheckRequest.ts` | A short-lived request from the command palette to the Games screen to open Check my games (the palette goes to Games first, the screen takes the request when it mounts). |
| `src/lib/gamesIntent.ts` | A short-lived request from another screen (Card health) to the Games screen to show the Archived list; taken once, heard by an open screen, forgotten after a few seconds. |
| `src/lib/gamesIntent.test.ts` | Tests for the request: taken once, heard by an open or a later screen, forgotten when nobody takes it. |
| `src/lib/nativeScroll.ts` | Scroll positions per screen and card (in memory) and the restore loop that waits for a screen to be tall enough and stops when the person scrolls. |
| `src/lib/nativeScroll.test.ts` | Tests for scroll memory and restore. |
| `src/lib/nativeSelection.ts` | Pure selection and focus rules: ranges, click results, Ctrl+A, pruning a choice, arrow, Page and Home or End moves. |
| `src/lib/nativeSelection.test.ts` | Tests for the selection and focus rules. |
| `src/lib/nativeStorage.ts` | Versioned, blocked-storage-safe remembered values (`ssm.ui.<name>.v1`) with validators. |
| `src/lib/nativeStorage.test.ts` | Tests for remembered values. |
| `src/lib/nativeWindow.ts` | Window size memory with the JS window API (no new dependency): fit to the screen and the minimum, restore at start, save on resize. |
| `src/lib/nativeWindow.test.ts` | Tests for the window size rules. |
| `src/components/kit/LiveLoader.tsx` | The one loading component for work that has something to show: a scene (card, library or updates) that reacts to real progress and discoveries, a meter, a live counter, the legend, recent finds and a throttled polite live region. |
| `src/components/kit/LoaderScenes.tsx` | The pictures of the loading system, in CSS and SVG only: the card that fills as things are found, game tiles that arrive and settle, and package tiles that resolve. (Long jobs use `JobPanel`, not a scene.) |
| `src/components/kit/loader.test.tsx` | Tests for the loading system: scene state from progress and discoveries, the throttled live region, reduced motion showing the same words and numbers, skeleton rows matching the real rows. |
| `src/components/kit/loaderModel.ts` | The state behind the loading scenes (pure functions and small hooks): progress snapshots, card segments, game tiles, update tiles, counter and spoken sentences, throttling, reduced-motion and hidden-window switches. |
| `src/components/kit/LoadingPanel.tsx` | What a screen shows while it reads for the selected card: a scene fed by the engine's progress for its topic, then placeholder rows. |
| `src/components/kit/Search.tsx` | SearchBox, FilterMenu, SortSelect and ViewToggle: the one quiet toolbar above any list of games. |
| `src/components/kit/StageStrip.tsx` | The care stage strip (the firmware, an emuMMC restore) as an adapter to `JobPanel`: the stages are the steps, the engine's bytes fill the bar, how long it has run, about how long is left when the counts allow, and whether this step can be stopped or why it cannot. |
| `src/components/kit/Toast.test.tsx` | Toasts wait while read (pointer or focus), scale with their text and keep an error until dismissed; a locked drawer has no close button. |
| `src/components/kit/Skeletons.tsx` | The inline ring and the skeleton rows, built from the real rows' own grid and classes (My Games, Add games, folders, plain) with a soft sheen. |
| `src/components/kit/SpaceBar.tsx` | Segmented space map: one segment per game (series colours from the tokens), "other" and free space, with a plain legend. |
| `src/components/kit/SpaceCheck.tsx` | Space bar: needed, free and over by, with deselect suggestions (install, export and clone wording). |
| `src/components/kit/Wizard.tsx` | Stepper header for guided flows. The body and the footer buttons are owned by the flow itself. A finished step can be a button that goes back to it (`onSelect`) and say what was decided there (`hint`); `COMPLETE` as the current step marks every step done. |
| `src/components/palette/CommandPalette.tsx` | The command palette (Ctrl or Command + K): one box to go to a screen, choose a card, pick the colours or open help, found with a few letters. A combobox on one input; it only moves around and says so at the foot ("It never changes a card"). |
| `src/components/palette/ShortcutHelp.tsx` | The keyboard shortcuts window, generated from the registry, with key caps for this computer. |
| `src/components/palette/ShortcutLayer.tsx` | The keyboard layer the shell mounts once: the shortcuts, the palette, the help window and the "g then ..." hint. |
| `src/components/palette/palette.test.tsx` | The palette and the shortcuts inside the real shell against the mock engine: open with Ctrl+K and find a screen, Escape returns focus, "?" shows the shortcuts, "g" then a letter goes to a screen, keys stay out of the way while typing or while a window is open, choosing a card and the colours. |
| `src/components/kit/LoadingStrip.tsx` | The slim status strip that replaces a picture block while a screen reads: the stage in words, the engine's real counts (never a zero), n of m, a sense of time and a finished sentence that goes away. Inside the app frame it is drawn into the status bar (docked), so it never moves the page. |

### `src/hooks`

| File | What it does |
| --- | --- |
| `src/hooks/useAppActions.tsx` | The two things a screen deep in the tree asks the app shell for: go to the Backups screen (the "Back up first" notice) and open a folder in the file manager ("Open folder"). Without a provider they do nothing. |
| `src/hooks/useCommandLayers.ts` | Whether the command palette and the shortcut help are open (never both) and the recent palette entries (ids only). |
| `src/hooks/useShortcuts.ts` | The one window-level key handler for every shortcut in the registry: "g then ..." sequences, single keys that wait while a person types or a window is open, and the palette key that works anywhere. F5 works from a field too. |
| `src/hooks/useSources.ts` | The two ways the first-run setup begins a sources list (the starter set and a file the person has); each resolves with a count and throws the engine's error for the dialog to show. |
| `src/hooks/useStageSeconds.ts` | How long a long job has run and how long its current stage has run (ticks once a second, not while the window is hidden). |
| `src/hooks/useUiSettings.ts` | Hook: UI settings, including whether the first-run setup was finished. |
| `src/hooks/useWorkspace.ts` | Hook: the app's own folders, read and changed from Settings and the setup. |

### `src/lib`

| File | What it does |
| --- | --- |
| `src/lib/commands.ts` | What the palette and the shortcuts can do: open a screen, choose which card the screens show, pick the colours, open help. Every command only moves around or changes how the app looks; a test keeps it so. |
| `src/lib/commands.test.ts` | Tests for the commands: only moving commands exist, the Waiting list appears only while something waits, a card is offered only when there is a choice, the colour choices. |
| `src/lib/fuzzy.ts` | The small fuzzy matcher the palette ranks with (letters in order, start of a word first, short names first); adapted from NXVault. |
| `src/lib/fuzzy.test.ts` | Tests for the matcher: accents, order, ranking, every word needed. |
| `src/lib/pageFocus.ts` | Focus helpers for the shortcuts: the search box of the screen shown, where typing happens, whether a window is open, and putting focus at the top of a new screen. |
| `src/lib/recents.ts` | The palette's recent command ids in this window's local storage (never a path, a key or card contents). |
| `src/lib/shortcuts.ts` | The one shortcut registry (`mod+k`, `?`, `/`, and `g` then a letter for every screen), the chord logic and the key caps; the handler, the help window and the palette hints are all generated from it. Also F5 and Ctrl+R (Look again) and the list keys (display only). |
| `src/lib/shortcuts.test.ts` | Tests for the registry: a second key for every screen and no repeats, no sequence is the start of another, chords, the "g then" sequence, key caps. |

### `src/i18n`

| File | What it does |
| --- | --- |
| `src/i18n/index.ts` | String lookup (t) with plurals; every user-facing text goes through it. |

### `src/locales`

| File | What it does |
| --- | --- |
| `src/locales/en.json` | English strings for the whole app. |
| `src/locales/copy.test.ts` | Keeps banned words out of the strings: roadmap promises, "Do it" and "Fix it" buttons, a bare "Try again", emoji, a second product name. |

### `src/styles`

| File | What it does |
| --- | --- |
| `src/styles/frame.css` | The app frame: the content column with its fixed page bar and the status bar under the window (with the docked loading strip), and their narrow-window rules. |
| `src/styles/actions.css` | The pressed and in-tile states of the button hierarchy (quiet and ghost shapes on hover, the small secondary buttons in tiles and strips), the view switch (a sunken track with a tinted chosen tab) and the pressed toolbar button; loaded after buttons.css so it wins over the older rules. |
| `src/styles/buttons.css` | The one button recipe: three sizes with fixed heights, primary (accent gradient, glow, top highlight), secondary (surface fill, quiet edge), quiet and ghost, danger, disabled, icon-only, and the forced-colours borders where a gradient is the only boundary. |
| `src/styles/ion-surfaces.css` | The Ion depth layer for surfaces (docs/UX.md 8.17): the one card recipe (surface colour, sheen, top highlight, card shadow, radius), interactive tile hover, the list card, the hero of a screen (the summary panel with its gradient icon badge), filter chips, progress fills, game tiles and the Settings group cards. |
| `src/styles/ion-controls.css` | The Ion controls: the switch, search glyph, tick box, key caps, path and details boxes, disclosure rows and form labels, on the same radii and quiet edges as the buttons. |
| `src/styles/ion-shell.css` | The Ion frame: the ambient wash behind the main column, the page bar and status bar, the sidebar a step darker than the page, the card tile and its capacity ring gradient, nav rows with a tint and an accent bar, the quiet foot, and the short-window sizing. |
| `src/styles/ion-overlays.css` | The Ion overlays: the blurred scrim, dialogs (largest radius), the drawer, menus, popovers, toasts and the command palette on the big shadow. |
| `src/styles/ion-feel.css` | The app-not-website rules: the arrow cursor, no selection on the window's furniture (content stays selectable), no overscroll bounce, no underline on a control. |
| `src/styles/my-sd.css` | My SD in one window: the tile grid (three, two or one to a row), the compact summary panel and checks strip. |
| `src/styles/base.css` | Reset, document type scale and native form controls. |
| `src/styles/clone.css` | Clone card as five steps: the step layout with a summary rail on a wide window, the ruled list of cards to pick from, the erase and preview notices, the review and result lists, and the sticky navigation at the foot. |
| `src/styles/clone-parts.css` | Clone card, What to copy: the ruled rows of the parts of the card, what is inside each, and the layouts. |
| `src/styles/controls.css` | Tags (pills), toggles, the segmented control, search, disclosure, empty states, forms (the buttons are in buttons.css). |
| `src/styles/dialogs.css` | Dialogs, the side panel, toasts, three-part errors and the undo bar: the only things that float. |
| `src/styles/flows.css` | Flows: footer bar (one grammar: outlined choices left, one filled button right, one height), stepper, plan review, space check and space map. |
| `src/styles/job-progress.css` | The long-job panel as a still picture: the ring (segments, gradient, head dot), the words, the step list, the numbers, the foot with Stop, the check burst of a done screen, a narrow layout and forced colours. |
| `src/styles/job-progress-motion.css` | The long-job panel moving: the ring's sweep and glow, the turning arc while waiting, the settle and the check burst, only inside `prefers-reduced-motion: no-preference` and for an alive panel, transform and opacity only. |
| `src/styles/library-panels.css` | My Games continued: filter menu, bulk bar, detail panel and the narrow-list rules. |
| `src/styles/library-add.css` | Add games, Choose: the per-game list, one toolbar row with compact chips, a slim summary and the running total pinned above Back and Next; the sticky library toolbar; the parts-drawer and phone rules. |
| `src/styles/library-folders.css` | The game folders of the Game library: the compact strip (a chip per folder, Manage folders), the managed rows (name, path, state, facts, one next step, menu) and the rename dialog. |
| `src/styles/folder-contents.css` | The folder manager's windows: the Contents window (header, filters, windowed list with group headers, notes) and the rename dialog. |
| `src/styles/library-screen.css` | The Game library collection overview, art-led windowed rows, grouped list, shared toolbar, narrow rules and details drawer, plus the per-game Add games list. |
| `src/styles/library.css` | My Games: art tile, list rows, picture tiles, status marks. |
| `src/styles/names-db.css` | The Game names panel (in Settings, drawn flat as a settings group), its one-line status in Games and the emuMMC games section. |
| `src/styles/loader-gallery.css` | The hidden loader gallery page: a reading column with every loading scene in a grid. |
| `src/styles/loader-motion.css` | The moving version of the loading scenes: every animation, only inside `prefers-reduced-motion: no-preference` and only for `data-motion="alive"`, transform and opacity only. |
| `src/styles/loader-scenes.css` | The loading scenes as still pictures: the card and its segments, game tiles and package tiles. |
| `src/styles/loader.css` | Loading: the LiveLoader frame (meter, counters, chips), the inline ring and the skeleton rows, plus the frame's own motion. |
| `src/lib/motion.ts` | The motion switch: the reduced-motion query, the shared durations in milliseconds, `motionAllowed()` (false with no `matchMedia`, no frames, reduced motion or under the test runner) and `forceMotionForTests`. |
| `src/lib/motionRoot.ts` | The two window-wide motion listeners: `html[data-hidden]` while the window is hidden (endless animations pause) and one delegated, frame-throttled pointer listener for the tile spotlight (`--mx`/`--my`; fine pointers only). |
| `src/lib/motionRoot.test.ts` | Tests for the hidden-window switch and the spotlight (once per frame, tiles only, none for touch, coarse pointers or reduced motion). |
| `src/hooks/useCountUp.ts` | A number that counts up on first show and eases to a later value; the final value at once without motion. |
| `src/hooks/useCountUp.test.tsx` | Tests for the count-up and `CountUp`: final value under the test runner, with no `matchMedia` and with reduced motion, the count with a hand-driven clock, the screen-reader text. |
| `src/hooks/useNavIndicator.ts` | Measures the current sidebar row and writes `--nav-y`/`--nav-h` for the sliding pill (layout effect, resize observer, fonts, scroll), with the first placement not animated. |
| `src/hooks/useNavIndicator.test.tsx` | Tests for measuring and placing the sidebar pill and for the hook following the current row. |
| `src/hooks/useScreenDirection.ts` | The sidebar order of the screens and which way a new screen travels in (down or up), derived in the render that shows it. |
| `src/hooks/useScreenDirection.test.ts` | Tests for the direction rule and for the order matching the sidebar. |
| `src/hooks/useMotionRoot.ts` | Installs the window-wide motion listeners once for the app shell. |
| `src/hooks/useSlidingThumb.ts` | Measures the chosen option of a segmented control and writes `--thumb-x/y/w/h` for its sliding thumb. |
| `src/hooks/useSlidingThumb.test.tsx` | Tests for placing the thumb under the chosen option, moving it, and placing nothing without a size. |
| `src/components/kit/CountUp.tsx` | A number that counts up (aria-hidden moving digits, the final text for a screen reader only while it counts). |
| `src/components/kit/ScreenArrive.tsx` | The wrapper that plays a screen's arrival once (`data-arriving` for 900 ms gates the stagger). |
| `src/components/kit/ScreenArrive.test.tsx` | Tests for the one-time arrival, no replay on re-render, and the key per screen in `ScreenSuspense`. |
| `src/components/kit/Segmented.tsx` | The segmented control wrapper that owns the sliding thumb (`div.segmented`, real buttons inside). |
| `src/styles/check-controls.css` | The custom checkbox and radio over real inputs (`appearance: none`, a mask check, a dot), sizes, states and forced colours. |
| `src/styles/motion-screens.css` | Motion, part 1 (docs/UX.md 8.18): screen arrival and direction, the staggered first show of tiles, rows and cards, ambient life (hero drift, badge ring, floating empty states, the spotlight), row feedback, the bar slide-up, the Homebrew filter crossfade and the hidden-window pause. |
| `src/styles/motion-controls.css` | Motion, part 2: button sheen, press scale, the switch spring, check and radio pops, the sliding segmented thumb and field focus easing. |
| `src/styles/motion-overlays.css` | Motion, part 3: scrim, dialog, drawer, menus, palette and the toast with its countdown. |
| `src/styles/motion-shell.css` | Motion, part 4: the sliding sidebar pill, the icon nudge, the badge bump and the capacity ring draw-in. |
| `src/styles/motion-progress.css` | Motion, part 5: the job panel's moving highlight, comet, completion pulse, check draw and particle colours, step pop and the one error shake. |
| `src/styles/motion.css` | The shared hover and press transitions (tile, card, chip, row, nav) and the fade-in and spin helpers, behind `prefers-reduced-motion: no-preference`; the rest of the choreography is in the `motion-*.css` sheets (docs/UX.md 8.18). |
| `src/styles/screens.css` | The game screens: Add lists, card health findings, choices, onboarding. |
| `src/styles/homebrew.css` | Homebrew and Firmware: section headings with their counts and the where-updates-come-from list (the panels, tiles and item rows are in kit-panels.css and item-rows.css). |
| `src/styles/games-workspace.css` | Games: the panel that lets the list views fill the content area (the heading and view switch are in the page bar) and the narrow-window rules. |
| `src/styles/games-check.css` | Check my games: the facts in the first window, the count and version beside a game's name, the mismatching files list, the collapsed good list and the remembered "Games checked ..." line. |
| `src/styles/archived-review.css` | The Archived list: the intro and summary, the sticky choose bar, the rows (picture, name and what the console remembers, storage, library status, two quiet actions), Show more, and the narrow layout. |
| `src/styles/settings-help.css` | Settings (the section list beside the groups, one column when narrow; ruled rows with the control on the row's own line) and Help (grouped cards, the what-each-page-is-for list, Activity). |
| `src/styles/setup.css` | The first-run setup: step dots, card and folder rows, the found-keys panel, the summary and the starter result, and the modal shell it uses. |
| `src/styles/shell.css` | The frame: the main column, page header, toolbar, sections and the narrow-window rules (the sidebar is in sidebar.css). The grid now has the sidebar, the workspace (fixed page bar over the one scroller) and the status bar row. |
| `src/styles/tokens.css` | Design tokens: the only place a colour, size, radius, shadow or duration is written (a light and a dark palette designed separately, the type scale, space, shape and size scales). Frame sizes (`--bar-h`, `--status-h`, `--content-pad`, `--tile-h`) and the 14 px `--text-small`. |
| `src/styles/contrast.test.ts` | Parses tokens.css and proves the contrast of both palettes (text 4.5:1, edges, icons and the focus ring 3:1) for every text and surface pair, and that no stylesheet sets a text colour on a background the proof does not cover. |
| `src/styles/sidebar.css` | The sidebar's structure: brand, the card tile with its picker and capacity ring, navigation rows with icons, and the top bar with a Menu panel under 800 px (its look is in ion-shell.css). |
| `src/styles/kit-panels.css` | The card-screen pieces: status pill, version chip, mood icon, summary panel, stat tile, step track, fold and filter chips (light: shadow; dark: lighter surface). Stat tiles are real tiles (surface, edge, hover, pressed, focus). |
| `src/styles/item-rows.css` | The item row card: one or two columns, and the narrow layout that moves the version and the status under the name. |
| `src/styles/styles.test.ts` | Tests for the stylesheet rules: no animation or transition outside `prefers-reduced-motion: no-preference`, loader and job-panel keyframes that only move transform and opacity, the still version of every loader, and the one-height rules of the footer buttons and toolbar fields. |
| `src/styles/care.css` | The card screens: header, freshness line, look-only banner, card checks strip, starter list, All cards list, search and filters, narrow-window layout. |
| `src/styles/backups.css` | The Backups screen: the repository rows (pills and buttons), the folder line, the result line after a check, the facts of a backup's review, the guard box of a restore, the "Back up first" notice and the stronger confirmation's tick. |
| `src/styles/care-change.css` | Changing a card from My SD: the plan panel, the result list, the bar for an Undo or a stopped change. |
| `src/styles/step-checklist.css` | The checklist's rows, locked and linked rows, the fixed status line, the busy dimming and the narrow layout, with tokens only. |
| `src/styles/boot-menu.css` | The Boot menu screen: entry rows with their pills and actions, the three ways to add, the forms inside the panels, and the menu-afterwards lists of the plan and result. |
| `src/styles/own-files.css` | "Your own files": the review panel's groups by kind, the tick for files that differ, and the every-file list. |
| `src/styles/palette.css` | The command palette, the keyboard shortcuts window and the "g then ..." hint. Tokens only. |
| `src/styles/room.css` | Make room: the space map and one list of things to tick beside a fixed summary (a sticky rail on a wide window, a bar at the foot of a narrow one), and the read-only ruled lists. |
| `src/styles/storage.css` | Storage in Settings: the ruled rows of what the app keeps, the review of a free-up under its row, and the retention switches. |
| `src/styles/native.css` | Native behaviours: the context menu, the drop overlay and the keyboard focus on list rows. |
| `src/styles/loader-shelf.css` | The library shelf, the named package tiles and the calm endings (done, error, cancelled) of every loader. |
| `src/styles/loader-strip.css` | The slim loading strip and the cells of a row that is still being read. |


### `src/utils`

| File | What it does |
| --- | --- |
| `src/utils/pageTitle.test.ts` | Tests for the window title: every screen has a name, one product name, the title follows the screen. |
| `src/utils/pageTitle.ts` | One product name and one window title per screen ("My Games - Switch SD Manager"). |

### `src/views`

| File | What it does |
| --- | --- |
| `src/views/HelpView.tsx` | Help: three short answers as cards, what each page is for, why some extras have no name, Activity (what the app did in this session, a status pill per line and a chip per kind to filter) and the support link. |
| `src/views/LoaderGallery.test.tsx` | Tests for the loader gallery: events built from the scripts, every scene present, the long-job panels, playing over time, the reduced-motion switch. |
| `src/views/LoaderJobDemos.tsx` | The gallery's long-job demos: scripted events for the bytes, steps, single-count and waiting panels and the finished burst. |
| `src/views/LoaderGallery.tsx` | The hidden loader gallery (`?mock=1&gallery=1`): every loading scene and every long-job panel mode (bytes, steps, one count, waiting, done) played with made-up progress, a reduced-motion switch, known or unknown totals, and the skeleton rows. |
| `src/views/lazyScreens.tsx` | The screens that load on demand (every screen but My SD), a placeholder that shows only after 140 ms, and the quiet warm-up while the app is idle after start. |
| `src/views/SettingsUpdates.test.tsx` | Tests for the Updates section of Settings: the one update_check setting, a check on request, an install only with a click. |
| `src/views/SettingsView.tsx` | Settings: a list of sections beside the groups (one column when narrow). Appearance (one segmented theme choice); Cards and keys (the key file in use, run setup again); Game names and pictures (the Game names panel: state, Update the list and its two switches); Updates and downloads (the app's own updates); Folders and storage (the data folder and the Storage panel); About. |
| `src/views/SettingsLayout.test.tsx` | Tests for the Settings layout: the section list in order, every group a region, a switch or select on the row of its label, short hints, the names switches kept here. |
| `src/views/StoragePanel.tsx` | The Storage panel in Settings: what the app keeps with sizes, a safe Free up that plans first and removes exactly the plan when confirmed, the saved copies' keep-the-newest choice, backups shown and never freed, and the retention switches. |
| `src/views/StoragePanel.test.tsx` | Tests for the Storage panel against the mock engine: sizes, plan before removal, cancel, keep-the-newest, backups never offered, a stale list in three parts, the retention settings. |

### `src/views/care`

| File | What it does |
| --- | --- |
| `src/views/care/AllCards.tsx` | "All cards": every attached card classified by what is ON it (`care_cards`), read again after every change; **Use this card** chooses one. |
| `src/views/care/care.test.tsx` | My SD against the mock engine: the five states, disabled actions that say why, Look again, rate-limit wording, rows that keep their place. |
| `src/views/care/careChange.test.tsx` | Making a card current against the mock engine: the plan first, nothing written until confirmed, the work, the result and Undo, one row at a time, errors, a stopped change. |
| `src/views/care/chooseSteps.test.tsx` | Choosing what a change does against the mock engine: a real labelled checkbox per step, unticking plans again for exactly the ticked ids and the sentence, label, steps and hash follow, the old plan cannot be confirmed while the new one is made, nothing ticked cannot be confirmed and says why, the themes follow Atmosphere, a start-up file is locked to the firmware, and Leave this one alone is written, counted, planned around and undone. |
| `src/views/care/replaceBuild.test.tsx` | "Use the newest build" against the mock engine: the different_build note carries `replace_id` and a file-date clue, the plan made again with `replace` plans the app as an ordinary update (count up, note gone) and keeps every other choice, the button is named for the app with its safety sentence, it works in the plain single-thing review too, and the Homebrew rows worth a look show the engine's own sentence (with the fixed one as the fallback). |
| `src/views/care/moves.test.tsx` | Layout moves and the honest review against the mock engine (the owner's SWITCH2 layout): the four apps that move are ticked updates with the move on their step and in the headline, the one the engine could not prove is not a tick and is shown once under "Not updated" with its three parts and the quiet "Leave this one alone", and the headline agrees with the lists ("Nothing to update" when things were skipped, "everything checks out" only when none were). |
| `src/views/care/CareGames.tsx` | The Games tile of My SD: what the library holds and, on request, how the card compares (with the "extra content" glossary tooltip). |
| `src/views/care/CareHeader.tsx` | The head of a card screen (My SD, Homebrew, Firmware): the page bar (name, the card line, Look again as the page action, filled only when the screen has nothing else to press) and the sentence for a card that is not a Switch card. The freshness line is not drawn inside the app frame (the status bar says it). |
| `src/views/care/careFirmware.test.tsx` | Getting the firmware ready from My SD against the mock engine: the one button, the plan that says nothing on the console changes until Daybreak, the stage strip, the result, the ready row, no button on a look-only card. |
| `src/views/care/CareStageStrip.tsx` | The progress of a change with a big download: names the care stages (Downloading, Checking, Placing and, for the emuMMC route, Updating the emuMMC) from the engine's stage names, draws the engine's real bytes or files on the shared strip, and says which steps can be stopped. |
| `src/views/care/useReachedStage.ts` | The furthest stage a long job has reached; the strip never goes back. |
| `src/views/care/combinedUpdate.test.tsx` | "Plug in and go" from My SD on a card with an emuMMC against the mock engine: one review and one confirm for the files and the firmware (emuMMC step last), the stage strip and what can be stopped, the result and the Undo that puts both back, a partly finished update planned again, and the missing key file. |
| `src/views/care/CareChange.tsx` | The panel of one change: the plan, the staged work (locked: no close button), the result with one Undo and the way to take the card out, the three-part error. |
| `src/views/care/CareTiles.tsx` | The tiles of My SD (start-up files, firmware, homebrew), the card checks strip (it says that the whole-card check is running, then what it found), the look-only banner and the read-only starter set. |
| `src/views/care/CareIcon.tsx` | An app's picture: its own file's icon, then the store's picture after a Look again, then the generated tile (a colour from the name and its first letter); visible rows only, six at a time. |
| `src/views/care/careModel.ts` | The pure side of My SD: the page mood, version and state words, the verdict and plain line of every status row (start-up files, firmware, apps, checks), grouping and filters, the plan preview sentence, ages and the online line. |
| `src/views/care/releaseFacts.ts` | The online facts of an app in plain words: "Newest 1.0.6 · 26 Jan 2026 · GitHub", the quiet "Released ..." line of an app that is up to date, and release dates through Intl (never raw ISO text); a part that is not known is left out. |
| `src/views/care/releaseFacts.test.ts` | Tests of the release dates and facts lines (plain dates, RFC 3339 times, unknown parts left out, start-up files). |
| `src/views/care/CareTidy.tsx` | The words of a tidy-up from Card health inside the care change flow: what goes, what stays ("Your other patches, such as bluetooth_patches, stay."), and the one sentence about what the plan takes off. |
| `src/views/care/CareReview.tsx` | The plan review (say before): the sentence, the themes named in advance, the steps with where each file comes from, the space, what was left out. |
| `src/views/care/CareChoices.tsx` | The checklist of Make this card current: the engine's `choices` as real checkboxes (Atmosphere, Hekate, each app, the firmware), the Home Menu themes as a linked row that follows Atmosphere, a locked row for a start-up file that goes in first for the firmware, a left-alone row with Stop leaving it alone, the Leave this one alone button and the line that says the difference from unticking. |
| `src/views/care/CareRows.tsx` | The item rows of Homebrew (start-up files and apps) with their status pill and change chip; each action opens a plan on a card this app may change, and a look-only card has none. |
| `src/views/care/CareRunsBar.tsx` | The bar at the top of My SD for a change that can still be undone, or one that was stopped half way (finish it or put the card back). |
| `src/views/care/MySdView.tsx` | My SD: the card at a glance in one window: the summary panel with its one sentence and one button, the tiles (each a whole target that opens its page), Your own files, the card checks strip, the change flow and the All cards list. The Game names panel is in Settings. |
| `src/views/care/useAutoChecks.ts` | The read-only checks that follow My SD's first look without a button: the card's firmware is read (once per card, when its emuMMC software was not read), then the whole-card health check runs and lands in the shared store; a failure is not retried by itself; the sidebar card line is refreshed. |
| `src/views/care/useCare.ts` | Loads the care status of the chosen card, looks again on request, feeds progress to the strip, never lets an old answer land on a new card. |
| `src/views/care/useCareChange.ts` | The state of one change: plan, review, work, result, undo and the three-part error. |
| `src/views/care/useCareScreen.ts` | What a card screen needs in one hook: the care status, the one change at a time, whether this app may change the card and why not, and the counter that rereads the undo bar. |

### `src/views/homebrew`

| File | What it does |
| --- | --- |
| `src/views/homebrew/HomebrewView.tsx` | Homebrew: what is on the card by its own files, as item row cards in ready to update, worth a look, on your card, added by you and you could add; search, filter chips, "Update 3 things" as the one primary, and a friendly empty and all-current state. |
| `src/views/homebrew/homebrewModel.ts` | The pure side of Homebrew: the sections (update ready, left alone, version unclear, installed, other apps, more to add), what Update everything changes, the filter counts and where the newest versions came from. |
| `src/views/homebrew/selectionModel.ts` | The pure side of choosing several things on Homebrew: which actions a row can be part of (Install, Update, Reinstall, Remove), none / some / all for a list, shift-click runs, pruning a choice after the card is read again, what a choice is made of and the bar's actions with their counts. |
| `src/views/homebrew/selectionModel.test.ts` | Tests of the choosing rules: start-up files only update, apps added by hand never chosen, no reinstall for an app newer than the lists, mixed choices and their counts, the filled action, runs and pruning. |
| `src/views/homebrew/SelectionBar.tsx` | The bar at the foot of Homebrew in Select mode: the count (read out), Select all, Clear and only the actions that apply with their counts; blocked (aria-disabled, with the reason) on a look-only card or while the card is read. |
| `src/views/homebrew/homebrewSelect.test.tsx` | Tests of the regrouped Homebrew screen against the mock engine: chips and sections, online facts, Select mode (boxes, list boxes, shift-click, keyboard names, count), the actions and the plans they start (`items` or `remove`), the removal review, result and Undo, a choice across Look again, look-only, and FTP rows. |
| `src/views/homebrew/homebrew.test.tsx` | Homebrew against the mock engine: the sections and counts (never a manifest count), one filled button, the plan before any write, a row's Install, a look-only main card, search, and where updates come from. |
| `src/views/homebrew/homebrewModel.test.ts` | Tests of how the Homebrew screen groups apps: a boot payload whose version cannot be read sits with what is on the card, is counted on its own in the summary line and is never called up to date. |
| `src/views/homebrew/homebrewNative.test.tsx` | Tests for Homebrew with the native behaviours: one tab stop, a row menu that opens plans and never changes the card, Ctrl+A and Esc, and the remembered filter chip. |
| `src/views/homebrew/truthFixes.test.tsx` | Tests for the truthful Hekate status (one status for the Homebrew list and the My SD tile, the old files named in plain words, current only when every copy agrees) and for the apps whose versions cannot be put in order ("Update to ...", "Reinstall the current version", never ticked by Update everything), and the label for apps in no list that Atmosphere itself wrote ("Part of Atmosphere"). |
| `src/views/homebrew/WhereFrom.tsx` | "Where updates come from" in plain words: the places that answer, how many apps each answered for, and that nothing is downloaded before a plan is confirmed. |

### `src/views/boot`

| File | Role |
| --- | --- |
| `src/views/boot/BootAdd.tsx` | "Add a way to start your console": the three templates as ruled rows in plain words (the original firmware with its fuse warning and no default), why one cannot be added on this card, and the form that asks for the plan. |
| `src/views/boot/BootChange.tsx` | The panel of one boot menu change: "Before you confirm" (sentence, what changes, the menu afterwards, warnings and refusals in three parts), the work, "After: done and checked" with Undo, and the three-part error. |
| `src/views/boot/BootEntries.tsx` | The entry rows (the card's own picture or a plain glyph, kind and default pills, move up and down buttons, Change) and the Change panel (start by itself, rename, note, picture, remove). |
| `src/views/boot/BootMenuView.tsx` | Boot menu: the summary panel, the entries, what needs a look, starting and waiting, the three ways to add, how a change goes and what stays safe; a card with no Hekate gets a calm explanation. |
| `src/views/boot/BootRunsBar.tsx` | The last boot menu change kept in sight with its Undo (and the way out of a change stopped half way). |
| `src/views/boot/MoveLine.tsx` | The one quiet line a move of a boot-menu entry leaves behind (Moved X up, with its own Put it back); a move is written at once, so there is no review panel. |
| `src/views/boot/BootSettings.tsx` | One compact row of two small selects: what starts by itself and the waiting time (1 to 20 seconds); a choice asks for a plan. |
| `src/views/boot/bootModel.ts` | The pure side of the screen: the sentence and mood, row pills, which findings are listed, confirm button words, waiting choices. |
| `src/views/boot/bootModel.test.ts` | Tests for the model: heroes for each state, pills, findings, confirm labels never "Do it". |
| `src/views/boot/boot.test.tsx` | The Boot menu screen against the mock engine: entries and pills, refusals in three parts, the plan before any write, work, result and Undo, reorder, no stock default, no Hekate, look-only main card. |
| `src/views/boot/useBootMenu.ts` | The card's boot menu (read again after every change), whether this app may change the card, and the one change at a time: plan, review, work, result, undo, error. A move of an entry is plan and apply in one step (same safe write and undo file) with an inline line, and falls back to the review when its plan has a warning, a refusal or nothing to do. |
| `src/views/own/OwnFilesChange.tsx` | The panel of one own files change: "Before you confirm" (sentence, the folder by kind, the tick for files that differ, what is left out in three parts, Undo available), the work, "After: done and checked" with Undo, the three-part error, and the short review of keeping the card's files in the folder. |
| `src/views/own/OwnFilesTile.tsx` | The "Your own files" tile on My SD: one plain line from the engine, one obvious next step, and the panel above. |
| `src/views/own/own.test.tsx` | The tile and panel against the mock engine: the plain line and the one filled button, nothing offered on a card the app may not change, the plan before any write, the verified result with Undo and the card back as it was, the tick for differing files, and keeping the card's files in the folder. |
| `src/views/own/useOwnFiles.ts` | The folder set against the card (read again after every change) and the one change at a time: plan, review, work, result, undo, the other direction, error. An old answer never lands on a newly chosen card. |

### `src/views/backups`

| File | Role |
| --- | --- |
| `src/views/backups/BackupFirstNotice.tsx` | The calm notice in the review of a change to the emuMMC: "No backup of this emuMMC yet" with a "Back up first" button that goes to the Backups screen, or "Backed up on <date>" and whether it was read back. Not blocking. |
| `src/views/backups/BackupMake.tsx` | The panel of one backup: the plan (what, where, free space with the 15 GB reserve, how long, what is written down, no console code), the two stages with Stop, the result, the three-part error. |
| `src/views/backups/BackupsView.tsx` | Backups, the one screen: the top sentence and its one button, the repository (a row per backup with Verify, Restore… or Add a record), the folder with Open folder, and Saved copies. |
| `src/views/backups/RestoreChange.tsx` | The panel of one restore: the comparison, who the backup came from (the guard), "Before you confirm", the card's name typed and, when the backup is not known to be this card and console, the sentence and one more tick; four stages; the result; the three-part refusals. |
| `src/views/backups/SavedCopies.tsx` | Saved copies: what the app kept before it changed the card's files, in plain words ("Before the update to your card's files, 1 Dec"), each with a quiet "Put it back". |
| `src/views/backups/backups.test.tsx` | The Backups screen against the mock engine: the top sentence, the repository, making a backup, Verify and Add a record, every guard (quiet match, other console, no record, no emuMMC, other size), the notice, Saved copies and the model. |
| `src/views/backups/backupsModel.ts` | The pure side of the screen: the top sentence, backup names, state and origin pills, the two stages of a backup. |
| `src/views/backups/restoreModel.ts` | The pure side of a restore: the four stages, when the person may stop, the review sentence, and the guard's words built from its fields. |
| `src/views/backups/useBackups.ts` | The repository for the card, the one backup at a time (plan, work, result, error) and the Verify or Add a record of one row. |
| `src/views/backups/useRestore.ts` | The one restore at a time: compare, review, work, result, put back, error; a stopped write reads the card again. |

### `src/views/system`

| File | What it does |
| --- | --- |
| `src/views/system/SystemSoftwareView.tsx` | Firmware: a summary panel with one button (Read it until the card's version is read, then Update), three plain facts (on the card, newest you can use, newest released) and one "What this does" fold; the route is found from the card. |
| `src/views/system/systemModel.ts` | The statement at the top of Firmware and its three steps, from the engine's verdict. |
| `src/views/system/system.test.tsx` | Firmware against the mock engine: the facts, both routes, one button, the plan before any write, the result with Undo, a look-only main card and an empty card. |

### `src/views/games`

| File | What it does |
| --- | --- |
| `src/views/games/ActionFlow.tsx` | Runs a plan with progress, cancel, result and undo; the shared flow of the game screens (move, update one game, tidy, and "Install again" of an archived update, extras or game: it looks for exactly that part in the game library first and shows `ReinstallBlocked` when there is no usable file). |
| `src/views/games/actionLabels.ts` | The words of a confirm button: every one names its act and object ("Move Castle Builders", "Remove 4 empty folders"), never "Do it" or "Fix it". |
| `src/views/games/AddGamesView.tsx` | Add games wizard in three visible steps: Folders (see AddWhere, with the folder manager embedded), Games (per game, see AddPicker) and Review (checking, adding and the finished screen). A finished step is a button that goes back to it and says what was decided. Plain words, one primary button per step. Takes `preselected` (application ids) as the deep link: it checks them against the library, opens on Choose with the ones that can be added ticked, and falls back to Folders with a plain sentence when none can. Going back keeps the choices; a failed add has Try again and a way back. |
| `src/views/games/AddWhere.tsx` | The "Folders" step: the folder manager (passed in as `manager`: the same rows as the Game library, so a folder is added, looked through, opened, renamed, paused or removed right here), the centred Add a folder when there are none, a note about what is left, and one action bar (the outlined choice left, the one primary decided by `addWhereModel` right). |
| `src/views/games/addWhereModel.ts` | The decision of the "Where from" step as a pure function: no folders, none usable, first look, a folder needs a look, or all ready (stale after a week), and which action is primary and which quiet. |
| `src/views/games/addWhereModel.test.ts` | Tests for that decision: every state, paused and unreachable folders, and the age hint. |
| `src/views/games/addGames.test.tsx` | The wizard against the mock engine: the primary button per state, the per-folder look, the deep link (ticked game, game not in the library, game already on the card, the workspace), choices kept going back, a failed add with the way back and Make room, and the empty list. |
| `src/views/games/actionBars.test.tsx` | Tests that an action bar has at most one filled button (on the right), outlined choices on the left and no text-only buttons, and that each folder row has one fixed right column. |
| `src/views/games/AddPicker.tsx` | The "Choose what to add" step as a per-GAME list from `library_list` with the card: filter chips with counts, the games chosen with their default parts, "Choose parts" in the drawer, "Choose everything new" and "Clear choices". |
| `src/views/games/healthSplit.ts` | How a health report's findings split into fine, worth a look (warnings first) and wrong; shared by Card health and My SD's checks strip. |
| `src/views/games/FindingCard.tsx` | One Card health finding as a card: title, word, the engine's three parts, ONE secondary fix button when the engine can fix it and the card may be changed, a quiet sentence, the details. |
| `src/views/games/useHealthFixes.tsx` | What the Card health fix buttons open: the console tidy flow, the care change flow with `tidy` (memory card folders, old signature patches), or the removal review (leftover entries); reads health and the sidebar again when a flow ends. |
| `src/views/games/healthFixModel.ts` | The pure side of the Card health fixes: which fix a finding offers, whether the card allows it, the care `tidy` values, the entries to remove, the sentence said before, and the one true sentence about empty folders no fix covers. |
| `src/views/games/CardHealthView.tsx` | Card health: a summary panel, three numbers (passed, worth a look, to fix), each finding as a card in three parts with its fix, and the checks that came out fine. |
| `src/views/games/CardSwitcher.tsx` | The card tile at the top of the sidebar: the chosen card as an object (capacity ring, name as the picker, space in words, health and look-only chips). The main card is always look-only. |
| `src/views/games/CloneParts.tsx` | The pieces of the Clone screen: a category tile (tick, size, plain sentence, what is inside with a tick per folder or game), a layout choice, the one-click "Leave out X" buttons and the "Clone writing is coming next" summary. |
| `src/views/games/cloneState.test.ts` | Tests for the Clone screen's rules: selection to request, locked tiles, the greyed-out Clone button, the over-space numbers and "Leave out X". |
| `src/views/games/cloneState.ts` | The pure rules of the Clone screen: what the person chose becomes the engine request, which tile is locked and why, when the Clone button is greyed out, how far over the space is and what one click on "Leave out X" does. |
| `src/views/games/CloneView.test.tsx` | The Clone card flow against the mock engine: five steps, the step indicator, the main card never offered as the new card, what will be erased, the rows and layouts, the live space bar, the closed next step, Leave out X, and a result that says nothing was written. |
| `src/views/games/CloneView.tsx` | Clone card as five steps (copy from, copy to, what to copy, review, result) with a step indicator, a summary rail and one primary action per step. The engine only plans, so the result says nothing was written. |
| `src/views/games/CloneSteps.tsx` | The first two steps of Clone card: the card to copy from and where the copy goes (what will be erased, the main card shown as never written to, the size check). |
| `src/views/games/ClonePartsStep.tsx` | The What to copy step of Clone card: the rows, the layouts, the space bar with Leave out X, the engine's refusals and notes. |
| `src/views/games/CloneFinish.tsx` | The review and result steps of Clone card and the summary rail: what would be read, erased and copied (before), and that nothing was written (after). |
| `src/views/games/flows.test.tsx` | End-to-end flows against the mock engine: the screens a person actually uses. |
| `src/views/games/chooseGames.test.tsx` | The checklist where games are listed: Make room ticks the big unplayed games (nothing ticked first), and a removal of several can untick a game and is planned again for the rest. |
| `src/views/games/gameFilters.test.ts` | Tests for game search, sort and filter. |
| `src/views/games/gameFilters.ts` | Pure search, filter and sort for the My Games screen (kept separate so it is unit tested); archived games are their own list. |
| `src/views/games/GameParts.tsx` | The parts of a game in the Game details panel: the game and its update with copyable ids, and every extra on its own row with a count header, search, state filter, sort, paging, select-many and the removal actions. |
| `src/views/games/GameLibrary.test.tsx` | The Game library screen and the Add games step against the mock engine: folders, a scan that fills the list, the 2,000-game DOM budget, search, filters with live counts, grouping, the drawer, choosing and the parts. |
| `src/views/games/gamesWorkspace.test.tsx` | The Games workspace against the mock engine: one h1 and four tabs, the screens behind them, arrow keys, the updates badge, folders with no card, and the no-emuMMC message inside the tab. |
| `src/views/games/GamesWorkspace.tsx` | Games: the one workspace for the games. The page bar holds a segmented control for the two views (On your card, In your folders) and two toolbar buttons for the tasks (Add games, Update my games, with its count); the screens sit behind them; carries games ticked in the folders to Add games. |
| `src/views/games/Onboarding.tsx` | The first screen with no card attached: one hero with three numbered steps and one Look again that answers (looking, then "No card found yet" with what to check); inside Games a quiet button to the game folders, which need no card. |
| `src/views/games/LookOnlyNote.tsx` | The one three-part note a screen shows when the chosen card is look only (Games, Update my games, Make room, Card health), in place of buttons that cannot work. |
| `src/views/games/gamesCoherence.test.tsx` | Tests of the Games section as one product: no tab row with nothing selected, focus moving to the new tab's panel, Home and End, the Add tab's way on, the first screen's Look again, the look-only note on every screen, why Choose games is off, and the card's health chip as a button. |
| `src/views/games/GamesCheck.tsx` | Check my games, one flow for every place that offers it: what it does and how long it takes, the running panel with Stop, the result, the stopped state and the three-part error. Read-only; its actions only open the existing Add games and Remove flows. |
| `src/views/games/GamesCheckResult.tsx` | The result of Check my games: the summary, the games that need a look first (what happened, what is still safe, what to do, the files that do not match), the good games collapsed and a note on archived games. |
| `src/views/games/gamesCheckModel.ts` | Pure rules for Check my games: time and size estimates, grouping and order of the result, the plain sentences, and the small per-card summary kept between visits (never for a check of some games). |
| `src/views/games/gamesCheckModel.test.ts` | Tests for the Check my games rules: estimates, grouping, the remembered summary and its wording. |
| `src/views/games/useGamesCheck.ts` | The running state of one check (before, running, result, stopped, error), the Stop that cancels, and the remembered summary per card. |
| `src/views/games/gamesCheck.test.tsx` | Tests of the Check my games flow against the mock engine: before, running, Stop, damaged and good results, the three-part error, the entries on Games, My SD and Card health, and that nothing is written. |
| `src/views/games/updateView.test.tsx` | Tests of Update my games end to end: why an empty list is empty (up to date, no folders, never looked through), counts of games, the way on after an update, Undo's wording, and the archived-update note. |
| `src/views/games/libraryFolders.test.tsx` | Tests of the folders tab's honesty: each folder's line (counts and when, never looked through, paused, unreachable, empty), when the library was last looked through, the empty states, the menu's focus, `chooseHint` and `scanDoneText`. |
| `src/views/games/folderContentsModel.test.ts` | Tests of the Contents window's model and the folder row's logic: grouping by game, the windowed layout over twenty thousand rows, the words for a version, a reason and a place, the one next step per folder state and the facts line. |
| `src/views/games/folderContentsModel.ts` | Pure model of the Contents window: group headers, the layout the windowed list draws from, and the words for a row (kind, version, place, reason). |
| `src/views/games/folderManager.test.tsx` | Tests of the folder manager against the mock engine: the row (path, copy, state, one next step per state), open through the label with its three-part failure, look through one folder, rename and its refusals, an older engine without the calls, and the Contents window (groups, filters, reasons, search, sort, focus back, paging a huge folder, honest empty and unreachable states). |
| `src/views/games/libraryNative.test.tsx` | Tests for the folder manager with the native behaviours: arrow keys across the folder rows, the row menu, and Delete only opening the remove question. |
| `src/views/games/copyText.ts` | Puts a text on the clipboard and says whether it could (a folder's path, a file's path). |
| `src/views/games/FolderContents.tsx` | The Contents window of one games folder: what the last look through found, grouped by game, with filters, search, sort, totals, plain reasons and a windowed list; reads the saved index only. |
| `src/views/games/SysnandNote.tsx` | The note at the top of the games when the app cannot change them, in the engine's own three parts (`facts.games.why`: SysNAND or a card it could not place), never a guess about where they live; and which keys it read them with. |
| `src/views/games/EmummcGames.tsx` | "In the emuMMC on this card": the games the emuMMC keeps in its own storage, read only, under a SysNAND card's games. |
| `src/views/games/NamesDbPanel.tsx` | The Game names database panel in Settings (one sentence about what it is, entries, date, one button, the two switches) and its one-line status in Games. |
| `src/views/games/namesDb.test.tsx` | Tests of the Game names panel, its Games status line, the emuMMC section, the picture and name sources in the details panel, the Lockpick advice and the Settings key file line. |
| `src/views/games/GameLibraryView.tsx` | The Game library: collection totals, folders, scan progress, shared search/filter/sort/group controls, art-led windowed game rows, detail drawer and "Add to card". |
| `src/views/games/GamesContext.tsx` | Shared state for the game screens: connected cards, the selected card, the update count the games plan found (the sidebar badge), a job runner and local favourites. |
| `src/views/games/GamesShell.tsx` | Wires the card screens into the app: the navigation model (what the sidebar holds, in order) and the routed views. |
| `src/views/games/LibraryDrawer.tsx` | The detail drawer of one library game (parts with their numbers, names and ids, what the folders are missing, the card, every file with its folder); tickable parts in the Add games step. |
| `src/views/games/LibraryFolders.tsx` | The folder manager (also embedded in Add games with `embedded`: only game folders, always in full, one Add a folder button; a folder that sits inside another says so): the game folders section (name, path to copy, state in words, counts, size and free space, ONE next step per state, a menu to see what is inside, open, look through only this folder, rename, pause or remove from the list), the rename dialog and the centred empty state. |
| `src/views/games/libraryModel.test.ts` | Tests for the list model: group headers, windowing over 2,000 games, the sticky header, versions in words and the choices of the Add step. |
| `src/views/games/libraryModel.ts` | Pure model of the library list (headers, layout, windowing, words for versions and tags, choices of games and parts). |
| `src/views/games/LibraryRows.tsx` | One row per game (cover, name and maker, versions, extras, size, tags) and the hand-windowed list with group headers and a sticky bar; shared by the library and the Add games step. |
| `src/views/games/LibraryToolbar.tsx` | Search, filter menu with live counts, folder, sort and group-by above the library list. |
| `src/views/games/useFolderActions.ts` | What a folder row can do, wired once for the Game library and Add games: open the folder in the file manager, give it a new name, and which of those the engine has. |
| `src/views/games/useLibrary.ts` | Shared state of the library screens: the folder list (counts from the saved index) and the scan (progress, safe stop, summary). |
| `src/views/games/useFolderContents.ts` | The Contents window's list: one folder's rows from the saved index, a page at a time, a new filter, search or sort starting again from the first page, late answers dropped. |
| `src/views/games/useFolderScan.ts` | The Game library screen's look-through: the whole library or one folder by its label, one at a time, with progress, a safe stop and the summary. |
| `src/views/games/MakeRoomView.tsx` | Make room: the space map, one list of what can be removed (games not played in a while and the empty folders, ticked in the same list), a fixed summary (rail or bar) with the total and the one button, the leftovers the app does not remove, and a one-line read-only view for a card whose games live in the console's own storage. |
| `src/views/games/MyGamesView.tsx` | My Games: a list (default) or pictures of everything on the selected card, with search, a filter menu, favourites and a detail panel; archived games sit behind one chip: a reviewed list (`ArchivedReview`) with their own panel, install again and remove entry, one game or several. |
| `src/views/games/ArchivedReview.tsx` | The Archived list on the Games screen: the intro, how many can be brought back, Look through my folders, the choose bar (Select all, Install N again, Remove N entries, the sentence about games that stay) and the rows, 50 at a time. |
| `src/views/games/ArchivedRow.tsx` | One archived game in the list: checkbox, art, name, what the console remembers, storage, the library status line and the two actions (only when the card may be changed). |
| `src/views/games/ArchivedDrawer.tsx` | The panel of an archived game: what the console remembers, what the game folders hold, Install again (always open, so the three-part reason shows) and Remove the leftover entry. |
| `src/views/games/archivedModel.ts` | Pure rules of the Archived list: what the console remembers in words, the folders' state, one game's match with the folders (complete, partial, older update, only an update, damaged, folder not reachable, not there, not looked through, no folders, unknown), the plain status sentences and the grouping by storage. |
| `src/views/games/archivedModel.test.ts` | Tests for the model: every status word, the folder facts, the counts and the storage groups. |
| `src/views/games/useArchivedMatch.ts` | One read for all archived games: one library list compared with the card and one folder read (never one call per game), plus the existing look-through flow; a cut-short list is "unknown", never "not in your folders". |
| `src/views/games/ReinstallManyFlow.tsx` | Install several archived games again: one selection call, then one plan, review, apply and check per storage (the memory card first, then the console storage), with a calm explanation when no folder holds any of them. |
| `src/views/games/GameDrawer.tsx` | The panel of a game on the card (parts, check, removal and move actions), split out of `MyGamesView.tsx`. |
| `src/views/games/archivedReview.test.tsx` | Tests for the Archived list against the mock engine: every library case, the folder states, one library and one folder call, install again for one and for several (two storages, two steps), remove with names, the panel and a look-only card. |
| `src/views/games/partsModel.test.ts` | Tests for the extras list: numbers, stand-ins, search, state filter, sort and "remove all extras" over a game with 6 and one with 99 extras. |
| `src/views/games/partsModel.ts` | Pure search, filter, sort and summary of a game's extras (kept separate so it is unit tested); numbers and names are the engine's. |
| `src/views/games/QueueView.tsx` | Waiting list: queued installs, removals and moves as rows with a state pill, the plain help for a job that stopped, and the one button that runs them. |
| `src/views/games/primaries.test.tsx` | Sweeps every game screen (and the My SD states) for "no screen has two filled primary buttons". |
| `src/views/games/reinstall.test.ts` | Tests for finding an archived part in the library: found by title id, partly found, an older file is not offered, a damaged one is said to be damaged, and no folder, a folder never looked through and no file are told apart. |
| `src/views/games/reinstall.ts` | Looks up one archived part (the update, the archived extras or a whole archived game) in the game library by the title ids the card lists, never by name: the selection to plan, or the one reason the library cannot bring it back (no folder, never looked through, no file, damaged, older than the console lists). Pure of screens. |
| `src/views/games/ReinstallBlocked.tsx` | The three-part answer of "Install again" when the library has no usable file (what happened, what is still safe, what to do) with ONE button to the Game folders. |
| `src/views/games/reinstallFlow.test.tsx` | "Install again" in place against the mock engine: the update and the extras (plan shown first, one confirm, done, Undo), the three-part answer with its one button, no folder, never looked through, an older file, an archived game, and Update from one game's panel plans that game only. |
| `src/views/games/buttonUp.test.tsx` | Small honesty fixes on the card list and its flows: the extras wording ("Remove 3 extras"), the note on ticked archived extras, Repair's retry after a failed plan, the waiting list's look-only note and the archived-only empty state. |
| `src/views/games/RepairFlow.tsx` | A game whose move was left half done: the plain two-choice screen, then the usual review, progress and checks. |
| `src/views/games/RemoveFlow.tsx` | Remove games: multi-select, confirmation by name, optional NSP copy first; archived games are removed as leftover entries (own words, no copy option). |
| `src/views/games/useClonePlan.ts` | Keeps the clone plan current: asks the engine again after a short pause when the choices change, one question at a time, and drops an answer that is no longer about the current choices. |
| `src/views/games/UpdateGamesView.tsx` | Update my games: what is newer in the library, one button, and the saved update policy. |
| `src/views/games/updatePolicy.ts` | The saved "How updates work" settings (extras, ask before 2 GB), read the same way by Update my games and the one-click update flow, and turned into the options `planUpdates` takes; and the counts of games the update screen, its tab and the sidebar badge share (`updateGamesFound`, `planGames`, `archivedPartGames`). |
| `src/views/games/updatePolicy.test.ts` | Tests for the saved update settings, their defaults, "include them", and the mock leaving updates over the limit, or without room on the card, out and counting them. |
| `src/views/games/gamesStream.test.tsx` | My Games read in stages: rows first, names filling in, no flash back to placeholders, the final list and the Done strip. |
| `src/views/games/useGamesList.ts` | The card's games arriving in stages: rows from the console's list, filled in as each name is read, replaced by the final list. |
| `src/views/dataLayer.test.tsx` | The whole app against the mock engine with its calls counted: My SD, Homebrew, every Games tab and back ask the engine nothing again, a game move forgets only the games, Look again reads once. |
| `src/views/games/useQueueCount.ts` | How many jobs wait in the Waiting list; the sidebar shows the entry only when something waits. |
| `src/views/games/versionWords.test.ts` | Tests for the one version vocabulary of both drawers. |
| `src/views/games/versionWords.ts` | One vocabulary for versions (Original release, Release n, Version n, Update 1.4.7) used by every list and both detail drawers. |


### `tools`

| File | What it does |
| --- | --- |
| `tools/README.md` | Where each former shell and Python card tool went (the Rust command that replaced it), the conventions for card commands, and how the passwordless helper works. |
