# API surface for the GUI (and agents)

One service layer, `src-tauri/src/core/api.rs`, backs three front doors: the Tauri commands in
`src-tauri/src/commands/games.rs` (this document), the `switch-sd-mgr mcp` server (`core/mcp.rs`, README
section "MCP server") and the command line. A GUI view never reads a card, parses a file or decides what is
safe: it calls a command, shows the result, and passes a confirmation token back. Everything below was written
from the code; where a type is described as "see X" the Rust struct is the exact reference.

**Scope.** This document covers the game manager: every `cmd_games_*` and `cmd_queue_*` command, `cmd_keys_status` and the card care commands (`cmd_care_*`, `cmd_firmware_latest`)
(all registered in `generate_handler!` in `src-tauri/src/lib.rs`), and every MCP tool. The older workspace commands of the
homebrew updater (`cmd_check_updates`, `cmd_run_update`, configs, sources, SSH, utilities, firmware download and so on) are
not repeated here. The command line has the `games` group (one command per MCP tool, see "Command line") and the older
flat research commands (`README.md` command table); what exists only there is listed under "Limits". The parity matrix
shows every capability on all three faces.

## Conventions

**Calling.** `invoke('cmd_games_install_plan', { target, packages, options })`. Tauri turns the Rust argument
names into camelCase: `title_id` is `titleId`, `out_dir` `outDir`, `firmware_dir` `firmwareDir`, `undo_file`
`undoFile`, `undo_out` `undoOut`, `dry_run` `dryRun`. Fields **inside** the objects (`TargetSpec`, plans,
reports) are snake_case exactly as listed.

**Errors.** Every `cmd_games_*` / `cmd_queue_*` command rejects with an object, never a string (`cmd_keys_status` is the one exception: it cannot fail in practice and its error type is a plain string):

```json
{ "code": "refused", "message": "…", "hint": "…" | null }
```

`code` is one of `invalid_argument`, `not_found`, `refused` (a safety rule or a plan refusal: nothing was
changed), `busy` (another heavy operation is running; try later), `cancelled`, `io`, `unsupported` (a platform with no card writer), `helper_missing` (the write was not authorised: `hint` holds the one-time setup command and says the operating system prompt works too; also the refusal of an installed helper whose protocol is too old, whose message starts "The card helper needs a one-time refresh" and whose `hint` is the same one command),
`confirmation_required` (the token is missing or stale: plan again), `path_not_allowed`, `internal`.
Show `message` (and `hint`) to the person; branch on `code`.
`api::ApiError::plain()` gives the three parts every message to a person has (what happened, what is still safe, what to do);
the command line and the MCP tool errors carry them as `still_safe` and `what_to_do`. In the Tauri object `still_safe` appears
only when an operation has a more specific sentence than the default for the `code` (the update errors do).

**Progress.** Long commands emit the Tauri event `games://progress` with
`{ operation, stage, message, done: number|null, total: number|null, found?: { "<key>": number }, discovered?: [{ id, label, kind?, result? }] }`
(`done`/`total` are set by the library scan). `found` (running counts, absolute: the newest wins) and `discovered` (the things found since
the previous event: a short friendly label, never a path) are optional extras that let a loading scene show what a read is finding while
it runs; they are left out when a read has nothing to say. The library scan fills them (stages `library:walking`, `library:inspecting`,
`library:done`; `found` = `{ games, updates, extras, damaged }`; `message` = a short name, never a path), `installed_titles` sends one
`read` event with `{ games, updates, extras }` and the games by name, and `library_plan` ends with `{ updates, missing, upToDate }`. `cmd_games_cancel()` stops the running operation at its next stage; `cmd_games_operation()` returns the
name of the running heavy operation or `null`. Only one heavy operation runs at a time (a second one rejects
with `busy`).

**Target.** Most commands take a `TargetSpec`:

```json
{ "image": "card:SWITCHTEST", "sd_root": null, "base_offset": null, "keys": null }
```

`image` is `card:LABEL` (an attached card, found by label: never a device node) or the path of an emuMMC image
file. Everything else is optional: the card's mount point, the emuMMC offset (from `emummc.ini`) and the keys
file are found automatically. **The GUI never sends a keys path**: the commands fill it in from
`<workspace>/keys/prod.keys`, `SWITCH_SD_MGR_KEYS`, the card or `~/.switch/prod.keys` (see `cmd_keys_status`).
The main card (label `SWITCH SD`) is written like any card since the owner lifted the testing lock on 2026-12-03 (`docs/DESIGN_SD_CARE.md` section 42); the one switch is `core/guard.rs`. A clone still refuses it as a destination.

**Plan, build, apply.** Anything that changes a card has three steps, and a token links them:

1. *Plan* (read-only) returns `plan_hash`.
2. *Build* needs `confirm = plan_hash` (it re-plans against the card as it is now and refuses if the plan
   changed), and writes a **delta file** (never a block device). Result: `delta: { path, ranges, bytes, delta_id }`.
3. *Apply* needs `confirm = delta_id`, checks the card still matches, and writes the card with the Rust
   `delta-apply` engine (`core/cardapply.rs`), elevated through the passwordless helper on Linux (installed once by
   `sudo switch-sd-mgr helper-install`) or the operating system's own prompt otherwise (also Windows and macOS); the same
   code the `delta-apply` command line tool runs. It returns `{ applied, undo_file, output }`.

The undo file the apply step saves is the card writer's low-level safety net (`cmd_games_undo`), not a
product feature: **removing a game has no undo** (protection is "export first", a confirmation naming the
game, and bulk selection, see "Remove"), and **a move is undone by moving the game back** (the same commands
with the other `to`). No command ever asks for or sees a password.

Two operations have a *finish* step because part of the change is written to the mounted card directly (a
delta only covers the console's own storage): a **move** (`cmd_games_move_finish`) and the **removal of a
game stored on the memory card** (`cmd_games_uninstall_finish`). Both run only AFTER the delta was applied,
and both are safe to repeat. Once a finish step ran, the delta's undo file would put back records that point
at files that are gone, so `cmd_games_undo` / `cmd_games_delta_apply` refuse that undo file in plain words
(see "Deltas, apply, undo").

## Commands

### Setup and devices

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_keys_status` (commands/keys.rs) | none | `KeyStatus` (also looks on every plugged-in card): `{ found, path, source: "environment"\|"workspace"\|"sd_card"\|"home_folder", readable, private_permissions, master_keys, header_key, bis_keys, title_keks, sd_card_sources, complete_for_games }`. No key value is ever returned. |
| `cmd_setup_status` (commands/setup.rs) | none | `SetupStatus` (read-only; the same JSON as the MCP tool and `games setup-status`): `{ mode: "portable"\|"per_user", settings_path, cards[{ label, device, mount, size_bytes, free_bytes, role, is_main, writable, recommended_for: "reading"\|"writing"\|null, selected, has_keys }], keys: { found, locations[{ source, path, readable, master_keys, complete_for_games, private_permissions, title_keys: number\|null, in_use }], private_folder: { path, exists, writable } }, folders: { workspace, data, card, custom, backups } (each `{ path, exists, writable }`), sources: { file, exists, count, starter_count, starter_origin: "data_folder"\|"legacy_build_folder"\|"built_in"\|null }, satisfied: { card, keys, folders, sources }, notes[] }`. Keys are looked for in the order environment, `<workspace>/keys`, the card in use, every plugged-in card (read in place, never copied), `~/.switch`; the first working file is `in_use`. `title_keys` is the number of entries of a `title.keys` beside the file (this app does not need it). **No key value is ever returned**: only counts and flags. The main card is listed with `writable: false`. `satisfied` says which first-run steps need nothing more, so the app skips them. |
| `cmd_setup_keys_folder` (commands/setup.rs) | none | `{ path, created }`. Makes the empty, owner-only folder `<workspace>/keys` (idempotent; nothing is copied into it). The MCP tool `setup_keys_folder` (needs `--allow-write`, takes no `confirm`: it only touches the app's own files) and `games setup-keys-folder` do the same. |
| `cmd_games_cards` | none | `Card[]`: `{ device, size_bytes, model, role: "main_card"\|"test_card"\|"rcm_loader"\|…, total_bytes: number\|null, free_bytes: number\|null, partitions: [{ device, label, fstype, size_bytes, mounted_at[], emummc_partition, total_bytes: number\|null, free_bytes: number\|null }] }`. `total_bytes` / `free_bytes` of a card are the file system size and free space of its **mounted** partitions added up; of a partition, its own. They are `null` (never 0) when the card or partition is not mounted or the platform cannot tell. `size_bytes` is still the raw device size. A card with Switch files but no emuMMC partition (a file-based emuMMC, or only the start-up files) has `role: "switch_card"`, never `other`. |
| `cmd_games_helper_status` | none | `{ platform_supported, method: "passwordless_helper"\|"os_prompt"\|"none"\|"helper_needs_reinstall", ready, helper_installed, helper_state: "not_applicable"\|"not_installed"\|"current"\|"needs_reinstall", helper_protocol: number\|null, helper_verbs: string[]\|null, protocol_needed: number, reinstall_reason: string\|null, udev_rule_installed, passwordless: bool\|null, helper_path, setup_command, note }`. `ready` is true when a write needs no further setup (the helper works, or the operating system prompt is available); a screen that blocks on a missing helper should use it. Whether the installed root-owned copy is still good enough is decided only by the **card helper protocol**: the copy reports its protocol number and its exact entry points through `helper-protocol` (read-only, no rights), and the program compares them with what it needs (`protocol_needed`, the entry points it calls). `current`: the copy speaks at least that protocol, still serves this program and offers every entry point it calls; a rebuild, other bytes or a newer file time never change that. `needs_reinstall`: the copy speaks an older protocol, was made by a newer program that no longer serves this one, lacks an entry point, was made before protocol numbers existed or could not be asked; `reinstall_reason` says which in plain words, `method` is `helper_needs_reinstall` and `ready` is false, because the write is refused until the helper is installed again (the old helper is never asked to write). `setup_command` is empty where nothing needs setting up (Windows, macOS; `helper_state` is `not_applicable`). `helper_up_to_date` (a byte comparison) no longer exists. |
| `cmd_games_operation` / `cmd_games_cancel` | none | `string\|null` / nothing |

### Games list

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_installed` | `target`, `online_names?: bool` (ignored since 2026-12-02: the Game names list is always used) | `{ label, firmware: "23.5.0"\|null, inventory, meta, parts, name_sources, notes[] }` (`parts` and `name_sources`: see "Parts of a game and names of extras" below). `inventory = { apps[], ticket_count, warnings[], unreferenced_content_meta[] }`; each app `{ application_id, registered_at, listed_version, required_version, records[], archived }` (`archived: true` when every record is hollow: no content and not in the content database; the console keeps the entry but the game was uninstalled, see docs/FORMATS.md "Archived games"); each record `{ title_id, version, kind: "application"\|"patch"\|"add-on"\|"other", storage: "built-in user"\|"sd card", in_content_db, contents[], ticket, archived }` (`archived`: the record is hollow, no content and not in the content database; a hollow update or add-on of an application that has content is an *archived part*: the game runs and the console would download that part again, never a problem; docs/FORMATS.md "Archived games"). `meta` maps `application_id` to `{ name, publisher, display_version, icon_path, storage: "built-in user"\|"sd card"\|"mixed", update_version, dlc_count, sizes: { base, update, dlc, other, total }, archived, name_source: "control"\|"console_cache"\|null, problem, warnings[] }` (all `null`/empty when the control data could not be read; `problem` says why). For an archived game `problem` is `null` (nothing is wrong) and `name`, `publisher`, `display_version` and `icon_path` come from the console's own cache (`name_source: "console_cache"`), or are `null` when the cache has none; the GUI then writes a plain stand-in from the id. The cache is one extra 270 MB read, made only when the card has archived games. `card_health` reports archived parts once, as the Info finding `archived_parts`. Removing the leftover entry of just one archived part is a normal partial uninstall plan (`items: [{ title_id: <the update or add-on>, cascade: false }]`) whose steps are `lab_verified: false` for a part on the memory card, so the build refuses it unless `unverified_ok` is passed; the GUI does not pass it. Reads names and icons from each game's control NCA, so it takes a while on a big card; progress is emitted. |
| `cmd_games_icon` | `path` (an `icon_path`) | `"data:image/jpeg;base64,…"`. Only files in the icon cache are served. |
| `cmd_games_title_detail` | `target, title_id` | `{ app, meta, uninstall }`: one application with its records and the uninstall plan for it. |
| `cmd_games_sd_ls` | `target, verify?: number` | `{ token_matches, nintendo, saves[], content[] }` or, with `verify`, `{ token_matches, verify }` (hashes that many content files). |
| `cmd_games_package_inspect` | `path, keys?, deep?` | `PackageReport` (see `nspfile::PackageReport`): `{ path, size_bytes, container, shape, metas[{ title_id, version, meta_type_name, required_system_version, contents[] }], tickets[], problems[], … }`. |

### Library

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_library_config` | none | `{ version, sources: [{ label, path, priority, enabled, include[], exclude[], purpose }] }` (empty list when never configured; `purpose` is `games`, `firmware`, `apps` or `themes` and defaults to `games` for an older file; only `games` folders are scanned) |
| `cmd_games_library_set_config` | `config` (same shape) | `null`; validated before it is saved |
| `cmd_games_library_scan` | `keys` (path), `request: { rescan?: bool, limit?: number, folder?: string }` (`folder` is a label: only that folder is walked, the others keep what the saved index holds, and only that folder's look-through mark is renewed; a folder that is unknown, kept for another purpose, paused or not reachable is refused in three parts before anything is read) | `ScanReport`: `{ sources: [{ label, path, enabled, readable, files_found, skipped_folders, error }], packages, inspected, reused, failed, removed, names_read, cancelled, elapsed_ms }`. Progress events stream what the scan finds (below). Once per base or update package the game's own name, maker, version label and artwork are read from its Control content (`names_read`); unchanged packages keep what was read, so a rescan reads nothing again. What a package holds is read from its content meta, never from its file name. (`keys` is the one place a path is passed: use `cmd_keys_status().path`.) |
| `cmd_games_library_plan` | `target, request: { only[], exclude[], pin{appId: version}, include_dlc, include_installs, no_updates, storage: "nand"\|"sd"\|"auto" }` | `{ plan_hash, firmware: "23.5.0"\|null, installed_applications, library_applications, plan: { actions[], queue[], blocked[], totals, space, warnings[] } }`. `space = { nand: B, sd: B }` (same `B = { needed_bytes, free_bytes, over_by_bytes, fits }` as the install plan): `needed_bytes` is everything the policy wants on that storage (the queue plus what was blocked for lack of space), so `over_by_bytes` is how far over the free space the whole wish list is; `free_bytes` is the card's real free space (also for `storage: "auto"`, which puts a game on the card when it fits there). An action is `{ kind: "install"\|"update"\|"add_dlc"\|"orphan_in_library"\|"installed_not_in_library"\|"outdated_but_no_source", application_id, title_id, from_version, to_version, reason, package: { path, source, size_bytes, compressed, display_hint }, storage: "nand"\|"sd", bytes, verdict: { installable, refusals[], warnings[], bytes_to_copy, needed_bytes, free_bytes, over_by_bytes, no_space }, selected }`. `no_space` marks an action refused for lack of space (it is in `blocked[]` with its size in `bytes`: the GUI can show it as "does not fit" and suggest what to deselect). `queue[]` steps `{ order, application_id, package, storage, title_ids[], bytes, installs_whole_package }` are what to install, in order. Compressed packages (NSZ, XCZ) are planned like plain ones (the installer streams them); the command line `library-plan` uses the same code, so it measures both storages' free space too. Needs a scanned library (`not_found` otherwise). |

### Game library: `library_folders`, `library_folder_contents`, `library_folder_open`, `library_list`, `library_game`, `library_select` (read-only)

One row per GAME, not per file. The same JSON on every face: MCP tools of the same names, command line `switch-sd-mgr games library-folders`,
`library-folder-contents`, `library-folder-open`, `library-folder-rename`, `library-list`, `library-game`, `library-select`, Tauri commands below. They read the SAVED index (written by `library_scan`) and never scan,
open a share or write anything; the card is read only when one is named (`card` for the tools, `target` for the commands; the inventory is
kept for 30 seconds, `fresh_card` reads it again). The folder list and the games come from the engine so the screens do no counting of
their own (the old "0 game files" on a folder came from a number kept only in memory until a scan finished in that session: the counts now
come from the saved index, so they are right before any scan).

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_library_folders` | none | `{ folders: [{ label, path, purpose, enabled, priority, state, reachable, last_scan, counts: { files, games, updates, extras, damaged }, size_bytes, free_bytes, total_bytes, changed }], packages, last_scan }`. `state` is `ready`, `not_scanned`, `paused`, `unreachable` (the folder did not answer a directory read within 3 seconds) or `not_scanned_here` (a folder for another purpose); `reachable` is null when not asked; `last_scan` is unix seconds and is now this folder's own look-through time (an index from before folders were marked gives the time the whole index was last brought up to date); `size_bytes` is what the files the index holds for the folder add up to; `free_bytes` / `total_bytes` are the drive's space (null when the folder did not answer or the system could not say); `changed` is true when something was added, removed or renamed at the folder's top or one level down since it was last looked through (deeper changes are found by looking through it), false when not, null when that cannot be told (never looked through, paused, not reachable) |
| `cmd_games_library_folder_contents` | `request: { folder, filter?: "all"\|"games"\|"updates"\|"extras"\|"unrecognised", query?, sort?: "name"\|"size"\|"version", offset?, limit? }` (`folder` is a label; `limit` 0 means 1,000, at most 20,000) | `{ folder: <the row above>, counts: { rows, files, games, updates, extras, unrecognised, damaged }, size_bytes, matched, matched_bytes, offset, limit, rows: [{ path, relative, file, dir, kind: "base"\|"update"\|"extra"\|"unrecognised", application_id, title_id, version, version_label, name, label, part_name, size_bytes, file_size_bytes, titles_in_file, compressed, damaged, reason: "damaged"\|"needs_keys"\|"not_a_game"\|null, problem }] }`. From the SAVED index only: nothing is scanned, hashed or read from the files. A game's rows sit together (base, update, extras), games ordered by `sort` (size and version by the game's total and newest), files the scan could not identify last. `counts` and `size_bytes` are the whole folder whatever the filter; `matched` and `matched_bytes` follow the filter and the words (every word must match the name, an id, the file name or where it lives). The kind comes from the content, never from the file name. Files the scan does not index (other kinds of file, files left out by the include and exclude words) are not listed. Only `games` folders; any other label is refused in three parts |
| `cmd_games_library_folder_open` | `folder` (a label) | `{ opened, folder, path }`. Opens the folder in the computer's file manager (`xdg-open`, `open` or `explorer`, started with the path as ONE argument, never through a shell). The folder is found by its label in the saved list: a path from the caller is never opened. A folder that does not answer within 3 seconds is refused in three parts, and so is a file manager that fails at once. Changes no file |
| `cmd_games_library_folder_rename` | `folder`, `newLabel` | `{ renamed, from, label }`. Writes the app's own files only: the saved list, the saved index (each package says which folder it was found through) and the folder's look-through mark follow, so its games stay listed; the folder on the computer is not touched. Refused (three parts) for a name that is empty after trimming, over 64 characters, with a control character or another folder's (letter case aside), and while a look through the folders is running |
| `cmd_games_library_list` | `target?: TargetSpec`, `request: { query?, filters?: [id], folder?, sort?: "name"\|"newest"\|"size", group?: "none"\|"letter"\|"folder"\|"status", offset?, limit?, online_names?, fresh_card? }` | `{ total, matched, offset, limit, rows: GameRow[], counts, groups: [{ key, count, start }], folders: [{ label, games }], packages, names_pending, card }` |
| `cmd_games_library_game` | `target?`, `application_id`, `online_names?` | `{ game: GameRow, base, update, extras: PartRow[], extras_summary: { have, known, size_bytes, named }, files: [{ path, folder, file, size_bytes, kinds, damaged, problem, compressed }] }` |
| `cmd_games_library_select` | `target?`, `request: { items: [{ application_id, title_ids?: [id] }], online_names? }` | `{ packages: [{ path, folder, application_id, title_ids, storage, size_bytes, whole_file }], games: [{ application_id, label, parts: [{ title_id, kind, version, size_bytes }] }], refused: [{ application_id, label, code }], size_bytes }`. `storage` is `sd` or `nand` for a game already on the card (its update and extras follow its base; an archived update or extra goes back to the storage its entry is on), else null; `code` is `damaged`, `no_game`, `unknown_game` or `nothing_to_add`. Give `packages[].path` to `cmd_games_install_plan` |

`GameRow` (about 300 bytes; 2,000 games are about 600 KB, sent once per query):

```json
{ "id": "0100e63013e60000", "name": "ASTRONEER", "name_source": "control", "label": "ASTRONEER", "publisher": "System Era Softworks",
  "icon": "/home/me/.cache/switch-sd-mgr/icons/0100e63013e60000-v0-ab12cd34.jpg",
  "base": { "version": 0, "display": "1.0.0" }, "update": { "version": 1179648, "release": 18 }, "extras": { "have": 3, "known": 5 },
  "size_bytes": 8123456789, "folders": ["Switch", "Switch_Moved"], "files": 5, "tags": ["missing_update", "duplicate"], "group": "A",
  "card": { "on_card": true, "base_version": 0, "update_version": 1048576, "extras": 2, "new_to_card": false, "update_ready": true,
            "extras_to_add": 1, "library_missing_update": false, "extras_only_on_card": 0, "cant_add": null,
            "add_title_ids": ["0100e63013e60800", "0100e63013e61003"], "add_bytes": 312345678 } }
```

- **Names.** `name` is the game's own name from its Control content (`name_source: "control"`), else the optional online list already on this computer
  (`"online"`, only with `online_names`), else null with `label` a plain stand-in `Game <title id>` (`"title_id"`). A file name is never a name; files are
  shown only in the detail as "found in folder X as file Y" (`files[].folder`, `files[].file`; the full `path` is for a tooltip).
- **Versions.** `base.display` / `update.display` is the version label the game shows when its Control content belongs to that part; `update.release` is
  `version >> 16`. `extras.have` is what the library holds, `known` adds extras only the card holds.
- **Tags** (most important first): `damaged`, `no_base` (an update or extras whose game is nowhere in the folders), `missing_update` (an extra says it needs
  a newer game than the library holds, or the card has a newer update), `missing_extras` (the card has extras the library lacks), `duplicate` (the same
  title and version in more than one package), then with a card `new_to_card`, `update_ready`, `extras_ready`, `on_card` or `not_on_card`, `cant_add`
  (`card.cant_add` is `damaged` or `no_game`), and `complete` when nothing needs a look. Colour is never the only signal: each tag is a word.
- **Filters** (`filters`, any of them; `counts` holds a number for each over the games matching the search and the folder, plus `all`): `complete`,
  `missing_update`, `missing_extras`, `damaged`, `duplicate`, `no_base`, `on_card`, `not_on_card`, `new_to_card`, `update_ready`, `extras_ready`,
  `ready` (new, update ready or extras to add); `extras_ready` is only for a game already on the card (a game new to the card brings its extras with it), `cant_add`. An unknown id is `invalid_argument`.
- **Grouping.** With `group` the rows come ordered by group and each row's `group` says which (`A`..`Z` and `#`, a folder label, or `needs_attention` /
  `ready` / `complete`); `groups` lists them in order with the position of the first row, so a screen draws sticky headers without looking at rows.
- **Parts** (`PartRow`): `title_id`, `kind` (`application`, `patch`, `add-on`), `number` (extras: the id's own index when every extra has one, else the
  position), `short_id`, `version`, `release`, `size_bytes`, `name`, `name_source`, `label` (a name or `Extra 3 (…b003)`), `in_library`, `folder`, `file`,
  `compressed`, `damaged`, with a card `on_card`, `card_version`, `addable`, and `selected_by_default`.
- **Choosing.** With no `title_ids` the default parts are what the card lacks or has older: a new game with its newest update and every extra, or just the
  update, or just the missing extras; with `title_ids` exactly those parts. A package is listed once even when several parts share it (`whole_file` says the
  installer will take everything in it).

The adapter side (`src/api/gamesApi.ts`): `libraryFolders`, `saveLibraryFolders` (through `cmd_games_library_set_config`, keeping each folder's include and
exclude lists), `scanLibraryFolders` (streams the events above as plain sentences and counts), `libraryList`, `libraryGame`, `librarySelect` (remembers each
result under `selectionKey(item)` so `checkSpace` and `planAdd` take the keys as `foundIds`; a game already on the card keeps its storage, so one plan may
make one group per storage), `libraryIcon`, and for the folder manager `libraryFolderContents`, `libraryFolderOpen` and `libraryFolderRename` (`src/api/realFolders.ts`; optional on the interface, an older engine leaves the buttons out) and `scanLibraryFolders({ folder })` for one folder. Removing a folder from the list also takes its games out of the saved index (the files are never touched).

### Add, update, remove, move

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_install_plan` | `target, packages[], options: { reinstall?, allow_downgrade?, keep_required_system_version?, to_sd? }` | `{ packages: [{ package, shape, size_bytes, needed_bytes, plan }], installable, bytes_to_copy, space, refusals[], deselect_to_fit[], plan_hash }`. `plan = { titles[{ title_id, version, kind, action: "add"\|"upgrade"\|"skip"…, steps[] }], refusals[{ code, title_id, message }], warnings[], bytes_to_copy, needed_bytes, free_bytes: number\|null, over_by_bytes, tickets_to_add }`. Every title also says `restores_archived` (the console lists it, an archived update, extra or game whose files are gone, and this install brings the files back into that entry: `action` is then `add`, the ticket slot and the entry are reused) and `entry_storage` (`console`, `card` or null: where the console keeps the entry now). **Why a plan cannot go ahead is always in `refusals`**: a package-level refusal (`plan.refusals[]`), a selection-level one (`refusals[]`) or, when every title is already on the card at that version, `{ code: "nothing_to_install", title_id, message }` naming the titles (a reinstall writes them again); `installable: false` never comes with an empty reason, and `cmd_games_install_build` refuses with that message (what is still safe: nothing was written) instead of a bare "nothing to install". The plan reads the memory card's own content list even for an install onto the console storage (`to_sd` false) when the card is mounted, so an archived part kept on the memory card is seen as archived; without it a title whose entry is on the card and whose list could not be read is skipped with a warning, never silently. **Space** (any number of packages, one `plan_hash`, one delta): `space = { nand: B, sd: B }` with `B = { needed_bytes, free_bytes: number\|null, over_by_bytes, fits }`; `nand` is the console storage, `sd` the memory card (needs `sd_root`; free is `null` when unknown, which never refuses). Only the storage the install goes to (`options.to_sd`) has `needed_bytes` (for the card it includes the 0x4000-byte header every file carries); the other shows its free space. `over_by_bytes` is 0 when it fits. Each package alone may fit while the selection does not: then `refusals[]` holds one `{ code: "no_space", message }` for the whole selection (`installable: false`) and `deselect_to_fit[]` lists package paths to leave out, biggest first, just enough to fit. A single package too big on its own has the same numbers in its own `plan` and a `no_space` refusal whose message reads "N bytes are needed but only F are free (over by O)". Per-item sizes: `packages[].needed_bytes` (bar segments) and `size_bytes` (file size). |
| `cmd_games_install_build` | `target, packages[], options, output: { delta_out?, write_image_directly?, timestamp? }, confirm` | `BuildResult`: `{ plan_hash, delta: { path, ranges, bytes, delta_id }\|null, report, note }`. `to_sd` installs also write the SD content files on the mounted card (the note says so). |
| `cmd_games_uninstall_plan` | `target, title_id, options: { keep_tickets? (true), cascade? (true), unverified_ok?, export_first? (false), export_dir? }` | `{ plan: { application_id, removes[], removes_application, archived, steps[], refusals[[code, message]], warnings[] }, plan_hash, game, export }`. `plan.archived` is true for the whole removal of an archived application: only the ns record file and the index entry go (one step, tickets always kept, no content, no export; see "Archived games" below). `game` is what the confirmation shows (see "Remove: protection and bulk"). |
| `cmd_games_uninstall_build` | `target, title_id, options, output, confirm` | `BuildResult` (the removal's own report at the top of `report`, plus `exports[]`, `sd_cleanup`). With `options.export_first` the game is exported first. A game stored on the memory card **keeps its files there**: nothing on the card is deleted by this step (see `cmd_games_uninstall_finish`). |
| `cmd_games_uninstall_bulk_plan` | `target, items: [{ title_id, cascade? (true) }], options` | `BulkUninstallPlanView`, see below. |
| `cmd_games_uninstall_bulk_build` | `target, items, options, output, confirm` (= the bulk `plan_hash`) | `BuildResult`: ONE delta for all items. |
| `cmd_games_uninstall_finish` | `target, title_id, confirm` (= the title id) | After the removal's delta was applied: deletes the removed games' files from the memory card and takes them out of the SD content database. `{ application, titles[], already_complete, report: { database_entries_removed, files_deleted, files_kept }, journal_warning? }`. Call it once with any title of the removal, bulk or not; calling it again, or for a removal with nothing on the card, succeeds with `already_complete: true, report: null`. `refused` while the console still lists the game (apply the delta first). Files another game's content list still names are kept (`files_kept`). `confirm` repeats the title id. |
| `cmd_games_move_plan` | `target, title_id, to: "nand"\|"sd"` | `{ plan: { application_id, to, records[], steps[], refusals[[code, message]], warnings[], bytes_to_copy, lab_verified }, plan_hash }`. Needs the card mounted (`sd_root`). |
| `cmd_games_move_build` | `target, title_id, to, options: { fast? }, output, confirm` | `BuildResult`: copies the game's files to the other storage (writes the card's files on the mounted card) and puts the console-side changes in a delta. **Undoing a move is moving the game back**: call plan/build/apply/finish again with the other `to`. |
| `cmd_games_move_finish` | `target, title_id, to, options, confirm` (= the title id) | `{ application, pending[], report, already_complete?, journal_warning? }`: after the move's delta was applied, removes what is left on the old storage (writes the card's files only). **Safe to repeat**: when nothing is left to do (always the case for a move to `sd`, whose cleanup is inside the delta) it succeeds with `report: null, already_complete: true` instead of refusing. |
| `cmd_games_move_repair_plan` | `target, title_id` | Read-only. For a game whose move was left half done (`card_health` finding `half_moved_game`): `{ application_id, evidence[], recorded_on: "console storage"\|"memory card", choices: [{ choice, ends_on, to: "nand"\|"sd", summary, repair, plan_hash }], note }`. `choice` is named by where the game ends up: `keep-on-console` or `finish-move-to-card` when the console's records point at the console storage, `keep-on-card` or `finish-move-to-console` when they point at the card. The card cannot tell which way the move was heading, so both are offered and each has its own `plan_hash`. `refused` when the game is not half moved or some file exists on neither storage; needs the mounted card (`sd_root`). |
| `cmd_games_move_repair_build` | `target, title_id, choice, options: { fast? }, output, confirm` (= that choice's `plan_hash`) | `BuildResult`, same shape as `cmd_games_move_build` (the game's files go to the chosen storage on the mounted card, the console-side changes into a delta). Then `cmd_games_delta_apply`, then `cmd_games_move_finish` with the choice's `to`. The old words `forward` / `back` are still accepted for `choice`. |
| `cmd_games_export_nsp` | `target, title_id, out_dir, options: { records?, combine?, allow_hash_mismatch? }` | `[{ path, bytes, hash_mismatches[] }]`; `out_dir` must not exist. |

### Remove: protection and bulk

Removing a game is final. There is no undo for it as a feature; the protection is instead:

* **Export first** (`options.export_first = true`, `options.export_dir = "<folder>"`): before anything is
  removed, every game is exported to NSP files (the same engine as `cmd_games_export_nsp`, every content
  file hash-checked against its content id) into its own sub-folder `<export_dir>/<name> [<application id>]`,
  and each package is read back and verified (it parses without problems, has the size that was written
  and together holds every title the removal takes out). If anything fails the folder of that export is
  removed again, the build is `refused` ("The export of X did not work (...), so nothing was removed from
  the card.") and nothing was removed. The plan checks the free space where the exports go
  (`export.over_by_bytes`) and that the sub-folders do not exist yet.
* **A confirmation that names the game**: the plan carries `game` for every title (below), so the screen
  can say "You are about to delete <name>" with sizes.
* **Bulk**: many games, one plan, one `plan_hash`, one delta, one confirmation listing them.

`cmd_games_uninstall_bulk_plan` result:

```json
{
  "items": [{
    "title_id": "0100…", "cascade": true,
    "plan": { "application_id": "0100…", "removes": [], "removes_application": true, "steps": [], "refusals": [], "warnings": [] },
    "game": {
      "application_id": "0100…", "name": "Game name" , "publisher": "…", "display_version": "1.0.2",
      "storage": "built-in user" , "on_sd": false, "records": 3, "has_update": true, "update_version": 65536,
      "dlc_count": 1,
      "sizes": { "base": 0, "update": 0, "dlc": 0, "other": 0, "total": 0 },
      "frees_bytes": 0, "export_planned": true, "export_path": "/…/Game name [0100…]"
    },
    "covered_by": null
  }],
  "executable": true,
  "refusals": [{ "title_id": "0100…", "code": "not_installed", "message": "…" }],
  "export": { "planned": true, "dir": "/…", "jobs": [{ "application_id": "0100…", "name": "…", "records": "all", "path": "/…", "titles": ["0100…"], "bytes": 0 }],
              "needed_bytes": 0, "free_bytes": 0, "over_by_bytes": 0 },
  "totals": { "games": 1, "archived_games": 0, "records": 3, "frees_bytes": 0, "sd_card_titles": 0 },
  "plan_hash": "…"
}
```

`items` come back in the order they are removed (add-ons, then updates, then bases; ties keep the order
asked; repeated titles are dropped). `game.storage` is `built-in user`, `sd card` or `mixed`; `name`,
`publisher` and `display_version` are `null` when the control data could not be read; `sizes` and
`frees_bytes` are plain bytes (`frees_bytes` counts only content nothing else uses). `covered_by` is the
title of an earlier item that already removes everything this one would (it is skipped). `executable` is
true only when every item can be removed and the export fits: a bulk build is all-or-nothing, so take the
titles in `refusals[]` (each `{ title_id, code, message }`; `title_id` is empty for a request-wide problem
such as `no_space` for the exports) out of the list and plan again. The single-title
`cmd_games_uninstall_plan` is the same thing for one item and returns `{ plan, plan_hash, game, export }`.

**Archived games.** There is no command of their own: an archived game is removed with the same plan, build, apply and verify as any game, with its application id as the title (`games uninstall-bulk-plan --title ID --title ID ...`, the MCP `uninstall_bulk_plan`, `cmd_games_uninstall_bulk_plan`). The plan marks it (`items[].plan.archived`, `items[].game.archived`, `totals.archived_games`), `frees_bytes` is 0, `export_first` has nothing to export for it, and `sd_card_titles` does not count it. The bulk build applies every archived item in **one** edit of the ns save (a hundred games take one read and one write, not a hundred), then the other items one by one; there is no memory-card finish step for an archived game. The plan hash covers `archived`. Plans for install treat an archived application as not installed, a move of one is refused (`not_installed`), `card_health` reports them once as the Info finding `archived_games` (never a problem, and not as `unlisted_games` or `games_on_other_card`), and the library diff offers them.

`cmd_games_uninstall_bulk_build` result: `BuildResult` whose `report` is
`{ items: [{ title_id, status: "removed"\|"covered", report }], exports: [{ application_id, name, path, files[], bytes }], sd_cleanup }`
(for a single title the removal's own report fields are also copied to the top of `report`).
`sd_cleanup` is `null` when none of the games is on the memory card, `{ pending: true, titles[], files }`
when it is (the card's files are still there: apply the delta with `cmd_games_delta_apply`, then call
`cmd_games_uninstall_finish`), or `{ pending: false, report }` for an image file that was written directly.
Flow for a game on the card: `plan` -> `build(confirm = plan_hash)` -> `delta_apply` -> `uninstall_finish`;
for a game in the console's own storage the finish is a no-op and may be skipped.

### Deltas, apply, undo

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_delta_info` | `path` | `{ file, delta_id, kind, description, created, label, ranges, bytes, by_partition{ name: [ranges, bytes] } }` |
| `cmd_games_delta_verify` | `path, image` (`card:LABEL`) | `{ identity_matches, ready_to_apply, already_applied, detail }` (read-only) |
| `cmd_games_delta_apply` | `path, confirm` (= `delta_id`), `undo_out?` | `{ applied, undo_file, output }`. Errors: `helper_missing` (hint = setup command), `unsupported` (a platform with no card writer; the delta is complete), `refused` (card changed, main card, or the undo file of a change whose finish step already ran: a finished move, or a finished removal of a game on the memory card; the message says what to do instead and `hint` is `move_plan` for a move), `confirmation_required`. |
| `cmd_games_undo_files` | none | `[{ path, exists, delta_id, info }]`, newest first |
| `cmd_games_undo` | `undo_file, confirm` (= the undo file's `delta_id`) | same as `cmd_games_delta_apply`. Low-level: not offered as a feature for removals or moves. The undo file of an install or a card-health fix still works as before; a finished move's or finished removal's is refused (the card writer's safety net would otherwise restore records whose files are gone). The refusal is recognised by the bytes the undo file expects on the card, kept in `~/switch-sd-backups/finish-journal.json`, so it also holds for renamed or copied files. |

### Queue (run a whole plan with progress)

The queue (`core/queue.rs`, file `~/.switch-sd-mgr/queue.json`) is resumable: running it again after a stop,
cancel or crash continues where it stopped. Running **prepares** every batch (delta files) and stops at "ready
to apply" unless the caller asks to apply.

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_queue_list` | none | `{ path, queue: { version, next_id, items[] }, state_text{ id: "waiting"\|"in progress (…)"\|"ready to apply"\|"done"\|"needs attention: …" }, labels{ id: name } }`. An item is `{ id, operation: { kind: "install"\|"uninstall"\|"move", … }, target, titles[], state: { state: "pending"\|"running"\|"ready_to_apply"\|"finishing"\|"done"\|"failed"\|"cancelled", … }, attempts, note, added, updated }`. `finishing` (`{ delta, delta_id }`) is used by moves and by removals: the delta is on the card and only the card-side half (`move_finish`, `uninstall_finish`) is left; `state_text` is "in progress (finishing up on the memory card)", or "needs attention: …" (also in `note`) when that failed. The next run retries only that step. |
| `cmd_queue_add_install` | `target, package, options: InstallOptions` | new item id |
| `cmd_queue_add_uninstall` | `target, title_id, options: UninstallOptions` | new item id (a queue of many removals is the other bulk path: one delta each, in a safe order). `export_first` is not part of a queue item. |
| `cmd_queue_add_move` | `target, title_id, to` | new item id. Running it builds the move, applies its delta (with `apply`) and then tidies up the old storage (`move_finish`) before the item is `done`. |
| `cmd_queue_clear` | `all?: bool` | number of items removed (finished ones, or everything) |
| `cmd_queue_run` | `dry_run?, apply?, confirmed?` | `{ dry_run, batches[{ items, outcome, summary }], waiting_for_apply[{ item_ids, delta, delta_id }], failed[], cancelled, finished }`. `apply: true` writes prepared deltas to the card and **needs `confirmed: true`** (the person said yes), else `confirmation_required`. Progress arrives as `games://progress`. |

### Clone to a new SD card (read-only plan)

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_clone_plan` | `request: ClonePlanRequest` | the plan below. Read-only: nothing is written to any card or device; the main card may be the **source** and is refused as a **destination**. Progress arrives as `games://progress` (`done` = files read so far). The app finds the keys itself. |

`ClonePlanRequest` (the same fields everywhere; the command line flags and the MCP arguments are the field names with dashes or
underscores): `{ source, keys?, keep?, skip_game?, skip_folder?, layout?, to?, to_size?, margin_percent?, cluster_kib? }`.
`source` is `card:LABEL`, a mounted folder (the FAT32 side only) or a disk image file; `keep` is a list of category ids (an
entry may hold several separated by commas; `all` means every category the layout can carry; absent means the defaults);
`skip_game` application ids of games stored on the memory card; `skip_folder` paths from the card's root; `layout` is `A`, `B`
or `C` (or `partition`, `file`, `files-only`); `to` is `card:LABEL` or an image file (only identity and size are read),
`to_size` a number of bytes (not with `to`); `margin_percent` (default 3, 0 to 50) is the free space kept; `cluster_kib` (default
64) one of 4, 8, 16, 32, 64. Command line: `switch-sd-mgr clone-plan --source card:SWITCHTEST --to-size 128000000000 --layout A
--keep emummc,settings --skip-folder roms` (also `games clone-plan`, same flags and JSON); exit code 1 when a destination and a
layout were given and the plan cannot be carried out, 0 for a plan or a look at a card without a destination, 2 for wrong arguments.

```json
{
  "version": 1,
  "source": { "kind": "card|folder|image", "label": "SWITCH SD"|null, "path": null, "model": null, "size_bytes": 0|null,
              "is_main_card": false, "has_emummc": true,
              "emummc": { "kind": "partition|file|unknown", "enabled": true, "folder": "emuMMC/RAW1",
                          "raw_partition_bytes": 0|null, "system_software": "23.5.0"|null } | null,
              "used_bytes": 0, "files": 0, "folders": 0, "unreadable_folders": 0, "scan_ms": 0, "folders_truncated": false },
  "destination": { "kind": "none|card|size|image", "label": null, "path": null, "model": null, "size_bytes": 0|null,
                   "is_main_card": false, "existing_partitions": [{ "label": null, "fstype": null, "size_bytes": 0 }],
                   "note": "Everything on this card would be erased."|null },
  "layouts": [{
    "id": "A|B|C", "name": "partition|file|files-only", "label": "…", "plain_summary": "…",
    "available": true, "unavailable_reason": null, "recommended": false,
    "carries": ["…"], "does_not_carry": ["…"],
    "fit": { "needed_bytes": 0, "free_bytes": 0|null, "over_by_bytes": 0|null, "fits": true|false|null, "reason": null|"Too much space needed: … over by 4.3 GB …",
             "minimum_needed_bytes": 0,
             "breakdown": { "data_bytes": 0, "slack_bytes": 0, "directory_bytes": 0, "emummc_partition_bytes": 0, "emummc_file_bytes": 0,
                            "filesystem_tables_bytes": 0|null, "partition_overhead_bytes": 16777216, "reserved_margin_bytes": 0|null,
                            "capacity_bytes": 0|null, "cluster_bytes": 65536, "by_category": { "settings": 0 } } },
    "warnings": ["…"], "deselect_to_fit": [ same items as below, for this layout ]
  }],
  "categories": [{
    "id": "homebrew_system|settings|emummc|games_on_card|saves_backups|captures|sysnand_sd_content|other",
    "label": "…", "explanation": "…", "bytes": 0, "count": 0|null, "files": 0, "allocated_bytes": 0, "size_known": true, "present": true,
    "selectable": true, "selected_by_default": true, "selected": true, "selected_bytes": 0, "skipped_bytes": 0,
    "requires": ["emummc"], "carried_by": ["A","B"], "unavailable_reason": null,
    "items": [{ "id": "folder:roms", "kind": "folder|game|emummc_game|files", "label": "roms", "path": "roms", "bytes": 0, "count": 0,
                "selectable": true, "skipped": false, "children": [{ "path": "roms/gba", "bytes": 0, "count": 0, "skipped": false }] }],
    "more": { "count": 0, "bytes": 0 },
    "details": { }
  }],
  "selection": { "layout": "A"|null, "layout_name": null, "viewed_layout": "A", "keep": ["settings"], "keep_requested": ["settings"]|null,
                 "explicit_keep": false, "skip_games": [], "skip_folders": [], "margin_percent": 3, "cluster_kib": 64 },
  "deselect_to_fit": [{ "kind": "category|game|folder", "id": "other", "label": "Everything else", "category": "other", "frees_bytes": 0 }],
  "executable": false,
  "refusals": [{ "code": "does_not_fit", "message": "…" }],
  "warnings": ["…"], "notes": ["…"],
  "plan_hash": "16 hex digits"
}
```

How to read it. `categories` are always all eight, in screen order; `bytes` of `emummc` is the raw partition size (a folder
source cannot know it: `size_known` is false). `count` is games where they are listed, files otherwise (`null` for the emuMMC
without the keys). `items` are the biggest folders of the category (`children` one level down), `game` items (games on the memory
card, `selectable`, with `details.has_update`, `dlc_count`), `emummc_game` items (games on console storage, **never**
selectable) or loose files; `more` totals what is not listed. `details` is per category: `homebrew_system`
`{ apps, overlays, sysmodules, game_mods, required_to_start }`; `emummc` `{ kind, folder, enabled, size_known, raw_partition_bytes,
gpp_bytes, nand_parts, system_software, games_listed, games_on_console_storage, games_bytes, saves: { files, bytes,
per_game_decodable: false, note }, other_emummc_folders, inseparable }`; `games_on_card` `{ games_listed, folder, content_files, note }`.
`selected`, `selected_bytes` and `keep` describe the layout being viewed (`selection.viewed_layout`: the chosen layout, else the
recommended one). Every layout's `fit` uses the same selection, filtered by what that layout can carry, so a screen can show the
three side by side; a layout with `available: false` (no emuMMC on the source for A and B) has no meaning for this card.

`executable` is true only when `selection.layout` and a destination are set, `refusals` is empty and `fit.fits` is true for that
layout: the Clone button is disabled otherwise, and when a refusal has code `does_not_fit` the screen shows the over-space signal
from `layouts[].fit.over_by_bytes` and `reason`, plus `deselect_to_fit`. Refusal codes: `no_layout`, `no_destination`,
`layout_unavailable`, `layout_needs_emummc`, `layout_cannot_carry`, `requires_missing`, `item_not_selectable`, `unknown_game`,
`keys_needed_for_games`, `emummc_size_unknown`, `file_too_big_for_fat32`, `does_not_fit`. Errors (the usual
`{ code, message, hint }`): `refused` for a destination that is the main card (the section 9.2 wording) or the same card as the
source or not an image file; `not_found` for a card or file that is not there; `invalid_argument` for an unknown category, layout,
game id or contradictory arguments; `busy`; `cancelled`. The plan is `fit.fits: null` until a destination is given.

The `plan_hash` covers the source's sizes, the selection (categories, skipped games and folders, margin, cluster size), the
layout and the destination, and is the same for the same inputs whatever order or spelling they come in; it will be the `confirm`
of the later build step (not built).

**How the desktop screen uses it** (`src/views/games/CloneView.tsx`, `src/api/cloneMap.ts`): the screen calls `cmd_games_clone_plan` once for every change of its choices
(after a pause of about half a second, one call at a time, and it drops an answer that is no longer about the current choices), so each tick reads the source card again. The
source and a destination card are sent as the card ids of `cmd_games_cards` (`card:LABEL`); a destination typed as a size is `to_size` in bytes (GB times 10^9, as card makers count).
`keep` is omitted until the person changes a tick, and then lists only categories the viewed layout can carry (`carried_by`) with their `requires` met, so the engine's
`layout_cannot_carry` and `requires_missing` refusals do not come from the screen itself. The Clone button is disabled unless `executable` is true; the screen
never offers the main card as a destination, and if the engine's refusal comes back it is shown in three parts with the engine's sentence under it. `mapCloneError` gives
the two destination refusals (main card, same card) their own sentences and leaves every other error to the usual mapping.

### Card health and firmware

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_card_health` | `target, verify?: number` | `HealthReport`: `{ overall, headline, findings: [{ code, severity: "good"\|"info"\|"advice"\|"warning"\|"problem", title, what_happened, still_safe, what_to_do, details[], bytes, safe_fix, count?, fix_count?, fix_kind?, fix_ids? }], storage[], space_map[], suggestions[], safe_fixes, tidy, repairs[], not_checked[], unchecked[], games? }`. `unchecked[]` is every check that could not run, each `{ code, title, what_happened, still_safe, what_to_do }`: never a finding and never a problem (`not_checked[]` keeps the one-line form). Every check that ran and found nothing is a finding with `severity: "good"` (`games_complete`, `no_leftovers`, `no_duplicates`, `no_half_done`, `lists_agree`, `enough_space`, `files_verified`, `card_matches`), so "checks passed" is the count of those. When no file was hashed (`verify` 0, the default), `unchecked[]` carries `not_hashed` ("Whether a game file is damaged") and its `what_to_do` points to the real check: "Press Check my games on the Games screen, or run `games check`" (`cmd_games_check`, below), which reads every file of every game. For a card (not an image file) the report also carries the card's own care checks that need a look (`care_status` issues of category `attention`, or severity warning or problem, read offline: `sigpatches_both`, theme and firmware-limit notes), as findings titled by what they are about ("Signature patches", "Home Menu themes", "Firmware"), so Card health and My SD never disagree; updates that are waiting and missing items stay My SD's business. If they cannot be read, one `unchecked` item `care_checks` says so (never a problem). `overall` is `problem` only when a finding is a problem, `needs_attention` for a warning, `good` otherwise and `not_checked` when nothing passed and something could not be checked. `games` is the card's capability (see "Where a card's games live" below). `details` is only a sample (at most 20 lines and a line "... and N more"): a finding's real number is `count` (never the length of `details`), and `fix_count` is how many of them the safe clean-up removes (`empty_folders` has one finding per storage: the console storage's has `fix_count` equal to `count`, the memory card's has 0). `tidy = { empty_folders_found, empty_folders_removable, empty_folders_removable_on_card, archive_markers }` is the one set of tidy-up numbers every screen shows (Make room, Card health, the clean-up plan). `empty_folders_removable_on_card` is how many of the memory card's empty folders the card tidy-up (`care_plan` with `tidy: ["empty_folders"]`) removes: the empty hash folders of an emuMMC-paired card whose games this app may change, 0 for every other card. **A finding carries its fix (2026-12-23):** `fix_kind` (left out when there is no fix) says which action the screen offers: `console_tidy` (the empty folders on the console storage: the safe clean-up, `cmd_games_fix_plan`/`cmd_games_fix_build`, `fix_count` as before), `card_tidy` (the memory card's empty folders: `care_plan` with `tidy: ["empty_folders"]`, `fix_count` = the folders it removes; only on an emuMMC-paired card whose games the app can change), `static_patches` (the care-derived `sigpatches_both` finding: `care_plan` with `tidy: ["static_patches"]`, `fix_count` = the signature folders and `patches.ini` it removes, `details` lists their paths) and `archived_entries` (`archived_games`: the console's leftover entries of archived games, removed through the game removal flow `uninstall_bulk_plan` with `fix_ids`, the application ids (16 hex digits, at most 500), `fix_count` = their number). On a card whose games the app cannot reach (`games.can_change` false) `console_tidy` and `archived_entries` are left out too, so a screen never offers a fix that the app would refuse. The `sigpatches_both` finding names the real folders found and says the person's own patches stay; the check counts only the documented signature folders (see `docs/FORMATS.md`). Read-only; the three plain-language fields are meant to be shown as written. `repairs[]` holds the plans for a game whose move was left half done (finding `half_moved_game`); apply one with `cmd_games_move_repair_plan` / `cmd_games_move_repair_build` (below), the MCP tools of the same names or the command line `move-repair --choice`. The health check cannot tell which way a stopped move was heading, so it never picks: the person chooses. No screen offers the choice yet. |
| `cmd_games_check` | `target, only?: string[]` (application ids, 16 hex digits; leave out for every game) | **Read-only; reads every content file, so it takes minutes (about 1 minute per 5 GB on a typical card).** The full integrity check of the installed games ("Check my games"): `{ card, checked_at, scope: "all"\|"some", overall: "good"\|"problem"\|"not_checked", headline, games[], totals, unchecked[] }`. `overall` is `problem` only when a game is `damaged` or `incomplete`, `not_checked` when nothing could be checked (a game list that is empty or only archived is `good`), else `good`; `headline` is one plain sentence. Each `games[]` item is `{ application_id, name: string\|null, version: string\|null, status: "good"\|"damaged"\|"incomplete"\|"unreadable"\|"archived"\|"not_checked", storage: "memory card"\|"console storage"\|"both", files_checked, files_total, bytes_checked, problems: [{ content_id, kind: "base"\|"update"\|"add_on"\|"other", what: "does_not_match"\|"missing"\|"wrong_size"\|"unreadable", bytes: number\|null }], what_happened, still_safe, what_to_do }` (the three parts are `null` for `good` and `archived`). `name` is null when no name is known (the sentences then say `Game <id>`, the stand-in the Library uses); `totals = { games, good, damaged, incomplete, unreadable, archived, not_checked, files, bytes }` (`games` counts every listed game, `files` and `bytes` what was read). `unchecked[]` is whole-check things that could not run (`{ code, title, what_happened, still_safe, what_to_do }`: the card does not pair with this emuMMC, a game asked for in `only` that is not installed, the console key file not opening...), never a problem. Every file is read in 1 MiB steps and judged by four things: it can be opened (the NAX0 header decrypts with the card's own keys: else `unreadable`, which is never called damage), it is there (else `missing` and the game is `incomplete`), the SHA-256 of the plain NCA starts with its content id (a genuine NCA hashes to its own name: else `does_not_match`) and, when that fails, its length against the file's own header and the size the console's records state (`wrong_size`, with `bytes` the length found). A file whose hash matches its id is intact whatever the record's size says. Where the files are read from: the memory card (split `<id>.nca` folders and single files, decrypted) and the console storage inside the emuMMC (the USER partition's FAT). The same mapping as My Games and Card health (the console's list, so a game is checked in all its parts). An **archived** game (the console keeps the entry, the files are gone) is `archived`, never a problem. Games in the console's own storage (`facts.games.home = "sysnand"`) are listed `not_checked` with three plain parts (this check cannot open those files yet), as is a game whose part is recorded on another card, or whose card side could not be opened (`unchecked` says why). **Progress:** `games://progress` events with `operation: "games_check"`, `stage: "check"`, `message: "Checking <game name>"`, `done` and `total` in **bytes** (the total is computed first from the sizes, so it is a true percentage), `found: { games_done, games_total }` (the games that have files to read), about every 150 ms; the last event has `done == total`. **Stop:** `cmd_games_cancel` (or Ctrl-C on the command line) ends it between reads with the `cancelled` error (nothing was changed: the check only reads). It holds the engine's operation lock (`games_check`), so nothing else runs meanwhile. Faces: the MCP tool `games_check` (`only` array), the command line `games check --image card:LABEL [--game ID ...] [--keys FILE]` (`games games-check` is the generated name; exit 1 when `overall` is `problem`), and this command. |
| `cmd_games_fix_plan` | `target` | `{ safe_fixes: { archive_bits[], empty_hash_folders[] }, findings[], archive_bits, empty_folders, fixable, plan_hash }`. Read-only. Only the SAFE clean-ups of the health check, on the console storage: a missing archive marker on a content folder, and empty hash folders. `findings` are the health findings that have `safe_fix: true`; `fixable: false` means nothing to do (building is then `refused`). The memory card is not read, so the plan does not depend on whether it is mounted. |
| `cmd_games_fix_build` | `target, output, confirm` (= `plan_hash`) | `BuildResult` with `report = { archive_bits_set, empty_folders_removed }`. Writes a **delta file only** (never the card; the main card is refused). Then `cmd_games_delta_apply(delta)`; the undo file it saves puts the card back (`cmd_games_undo`). There is no finish step: a safe fix has nothing on the mounted card to tidy up. |
| `cmd_games_firmware_status` | `target` | `{ installed: "23.5.0"\|null }` |
| `cmd_games_firmware_plan` | `target, firmware_dir, hardware: "mariko"\|"erista"` | `{ nca_to_add, bytes_to_add, nca_to_remove, … }` (read-only). Writing a firmware is only available on an image file through the `firmware-install` command line tool; it is not offered for a card here. |

### Parts of a game and names of extras: `installed_titles` (`parts`, `name_sources`) and `title_names`

Added for the Game details panel (docs/UX.md "Game details"). The same JSON on every face: MCP `installed_titles` / `title_names`; command line
`switch-sd-mgr games installed-titles` and `games title-names [--title-ids ID ...] [--refresh] [--force]`; Tauri `cmd_games_installed`
`cmd_games_title_names`. Built by `core/titlenames.rs`; nothing writes a card.

`installed_titles.parts` maps an `application_id` to `{ base, update, extras[], extras_summary, other[] }`. **Every extra (DLC) is its own row**:

```json
{ "title_id": "01005d100807b003", "kind": "add-on", "number": 3, "ordinal": 3, "id_index": 3, "short_id": "…b003",
  "version": 65536, "release": null, "size_bytes": 7340032, "state": "installed", "storage": "card", "in_content_db": true,
  "has_ticket": true, "name": "Expansion Pass", "name_source": "online", "label": "Expansion Pass" }
```

`kind`: `application`, `patch` (the update; `release` = `version >> 16`), `add-on` or `other`. `number` is what the screen shows ("Extra 3"): the low 12 bits
of the id when every extra of the game follows the add-on layout (`0100XXXXXXXXY000` has add-ons `0100XXXXXXXX(Y+1)NNN`) and the indexes are distinct and
non-zero, otherwise the position in id order (`ordinal`). Extras are in id order. `state`: `installed`, `archived` (hollow: no files, the console keeps the entry),
`not_listed` (files present, not in the content database) or `unknown` (the database could not be read). `storage`: `console` or `card`. `name` is **null** when
nothing knows it (the card stores no names for extras: see docs/FORMATS.md "Names of extras") and `label` is then a plain stand-in, `Extra 3 (…b003)`, never
"Extra pack"; `name_source` is `card` (the base game's own control data), `online` (the optional public title list) or `library` (a library file name) when
`name` is set. `extras_summary` is `{ count, installed, archived, size_bytes, on_card, on_console, named }` (`size_bytes` counts extras with files). `update` is the
newest update record; any other record (a second update, an unknown kind) is in `other`. `name_sources` is `{ online: OnlineState, library_titles_named }`.

`title_names` (read-only): request `{ title_ids?: string[], refresh?: bool, force?: bool }` (Tauri `cmd_games_title_names { request }`, MCP arguments the same,
`--title-ids`/`--refresh`/`--force` on the command line). The network is used **only with `refresh`**: one conditional request (`If-None-Match`,
`If-Modified-Since`, gzip asked for) for `https://raw.githubusercontent.com/blawar/titledb/master/US.en.json` (a public list, MIT; the file is one whole list, so nothing
about a card, a title or a person is sent), through the approved-host downloader. A list younger than three days is not asked for again unless `force`. The list is
reduced to `title id -> name` and cached as `title-names.json` in the user cache folder. Result:
`{ names: { "<id>": { name, name_source: "online"|"library" } }, missing: [id], online: OnlineState, library_titles_named }` where
`OnlineState = { state: "off"|"not_checked"|"cached"|"fresh"|"checked"|"offline", source, fetched_at, age_seconds, titles_known, requests, changed, message }`
(`changed`: the list on this computer changed during the call). Offline, or when the answer is not understood, the list already on this computer stays in use
and `state` is `offline`. Names from the library come from the file name of a scanned package that holds exactly one title, an add-on (a hint for people; a package with
several titles names nothing). Order: the card's own name first, then the Game names list (`online`), then the library, then a stand-in. The old "Look up game and extra names
online" setting (`UiSettings.online_names`) is retired: the engine always uses the Game names list when this computer has it, and `online_names` on `installed_titles`,
`library_list`, `library_game` and `library_select` is accepted and ignored.

### Storage: `storage_status`, `storage_plan`, `storage_free`, `storage_settings` (docs/DESIGN_SD_CARE.md section 40)

What the app keeps on this computer, how big it is, and a safe way to free it. `core/appstorage.rs` decides; `core/api/appstore.rs` is the thin layer. Tauri commands
`cmd_storage_status`, `cmd_storage_plan { request }`, `cmd_storage_free { request, confirm }`, `cmd_storage_settings { change }`; MCP tools and `games storage-status` / `storage-plan` /
`storage-free` / `storage-settings` with the same JSON. No card and no key file is ever read or written.

* `storage_status` (read-only): `{ items: [{ id, title, what, folder, bytes, files, newest, freeable, would_free, partial, entries, biggest }], total_bytes, settings, message }`. Item ids:
  `downloads`, `stage` (prepared changes), `app_caches` (icons, controls, library index, online answers), `names_db`, `undo_files` (`*.delta` in `~/switch-sd-backups/deltas`), `saved_runs`
  (`~/switch-sd-backups/care/<run>`) and `backups` (`freeable: false`: its `biggest` things are listed, nothing is ever removed). `entries` (undo files and saved runs only):
  `{ id, card, bytes, created, keep, why_kept }`. `settings`: `{ auto_free, downloads_days, keep_per_card, last_auto_run }`; defaults **on, 30, 5**.
* `storage_plan` `{ item, older_than_days?, keep? }` (read-only): `{ item, title, plan_hash, older_than_days, keep, remove: [{ path, bytes, why }], kept: [{ path, why }], bytes, files, nothing_to_do, summary }`.
  `older_than_days` is for downloads; `keep` (default the setting, at least 1) for `undo_files` and `saved_runs`: the newest this many of every card stay. `backups` is refused.
* `storage_free` `{ item, older_than_days?, keep?, confirm }` (a write tool: it removes files in the app's own folders; `confirm` is the plan's `plan_hash`): plans again and refuses as
  `confirmation_required` (the screen says the list is stale) unless the hash is the same. Result `{ item, removed, freed_bytes, failed: [{ path, why }], message }`.
* `storage_settings` `{ auto_free?: "on"|"off", downloads_days?: 1..365, keep_per_card?: 1..50 }` (a write tool for `storage.json` in the config folder): returns the settings; an out-of-range number is refused.
* **Guards (all enforced in the engine, proven with temporary folders):** only direct children of the item's own folder (or the fixed list of cache files); a link, or a folder holding a link, is never followed or removed;
  nothing changed in the last hour; the newest saved copy of every card; a staged plan a waiting plan (younger than 7 days, never run) or a run that is `applying`, `undoing` or `rollback_failed` still needs;
  an undo file an unfinished `finish-journal.json` entry names (a damaged journal refuses the plan); a file that cannot be read as an undo file or a saved run is kept; `care-packages.json`, `names-db.json`,
  `finish-journal.json`, the keys and every backup are never in any list.
* **Automatic run:** once a day, 45 seconds after start, only when `auto_free` is on: downloads older than `downloads_days` and staged plans nothing needs. Nothing else is automatic. Silent.

### The Game names database: `names_db_status`, `names_db_update`, `names_db_settings`, `names_db_pictures` (docs/DESIGN_SD_CARE.md section 37)

A public list of game names and pictures (`blawar/titledb`, `US.en.json`, MIT; about 90 MB of text, about 26 MB on the wire, about 29 000 titles with a name), downloaded as ONE
file, kept up to date, never sending anything about a card or a person. `core/namesdb.rs` decides when and how; `core/titlenames.rs` reads it. The card's own name or picture
always wins; the list only fills in what the card could not give. Tauri commands `cmd_names_db_status`, `cmd_names_db_update { request }`, `cmd_names_db_settings { change }`,
`cmd_names_db_pictures { request }`; MCP tools and `games names-db-status` / `names-db-update` / `names-db-settings` / `names-db-pictures` with the same JSON.

* `names_db_status` (read-only, no network): `{ description, source, state: "not_downloaded"|"ready", entries, pictures_listed, pictures_cached, updated_at, checked_at,
  age_seconds, download_size_hint_bytes, keep_up_to_date, fetch_pictures, auto_check_due, last_attempt_at, last_attempt_ok, message }`. `updated_at` is the day this computer
  got the list it holds, `checked_at` the last time it was confirmed current.
* `names_db_update` `{ auto?: bool }`: one conditional request (`ETag`; a 304 costs a few hundred bytes and never downloads the list twice). The new list is parsed (the expected
  JSON, at least 1 000 titles, not less than half of the old list) before it atomically replaces the old copy; any failure keeps the old copy. `result`: `downloaded`, `updated`,
  `up_to_date`, `offline` (with `note`; the copy on this computer keeps working), and with `auto` also `not_asked` (the switch is off) and `not_due`. `auto` is what the app does
  when it starts: only when `keep_up_to_date` is on and the last look is more than a day old (an hour after a failed look). Result: `{ result, requests, titles_changed_by, note, status }`.
* `names_db_settings` (a write tool for the app's own settings file `names-db.json`; command line values `on` / `off`): `{ keep_up_to_date?: "on"|"off", fetch_pictures?: "on"|"off" }`,
  returns the status. `keep_up_to_date` defaults to **on**, `fetch_pictures` to **off** (fetching a picture tells the image host which game is looked at).
* `names_db_pictures` `{ title_ids }`: refused in three plain parts unless `fetch_pictures` is on. At most 60 per call; each picture is fetched once from
  `img-eshop.cdn.nintendo.net` (the only part of the address taken from the list is a 64-digit hash) and kept as `known/<title id>.jpg` in the icon cache. Only for games the card
  has no picture for. Result: `{ requested, already_here, fetched, not_listed, failed, left, note }`.

`AppMeta` (`installed_titles.meta[id]`) gained `icon_source` (`card`|`database`) and, on a card read from its own files, `base_state` (`present`|`needs_newer_key`|`not_on_card`) with
`base_reason`; `name_source` is `control`, `console_cache`, `online` (the Game names list) or `library`. `sysnand` gained `base_not_readable`, `base_not_on_card`, `key_gaps`
(`{ application_id, part: game|update|extra, needs_key, key_generation }`) and `key_gap_advice` (three plain parts naming Lockpick_RCM). What each console's Control said is kept
per console code under `controls/<code>/` in the cache folder (keyed by game, version and Control content id), next to the pictures in `icons/`, so the next look is instant.

### The emuMMC's own games: `emummc_games` (read-only)

`cmd_games_emummc_games { target }`, MCP `emummc_games`, `games emummc-games --image card:LABEL`. On a card whose own games live in the console's own storage (`games.home` `sysnand`)
and that has a usable emuMMC: `{ applicable, readable, label, firmware, inventory, meta, parts, recorded_on_card, why, note }` in the shape of `installed_titles`, listing only
the applications with files in the emuMMC's own storage (`recorded_on_card` counts the ones its list records as stored on the memory card: no files, not listed). `note`: the console
does not use these games unless it is started from the emuMMC entry. `applicable: false` for every other card.

### Card care (read-only): `care_cards`, `care_status`, `firmware_latest`, `icon_get`, `catalog_list`

Phase 1 of `docs/DESIGN_SD_CARE.md` ("Card truth"). The three commands read files and, only when `refresh` is asked, the network;
they write no card and no device (the only thing written is the app's own online cache `care-online.json` in the user cache folder).
The same JSON on every face: MCP tools `care_cards`, `care_status`, `firmware_latest`; command line `switch-sd-mgr games care-cards`,
`care-status`, `firmware-latest`; Tauri commands below. Mock-ready: every field below is plain JSON; versions are strings (`"23.5.0"`),
`null` means "could not be found out" (never zero or an empty string).

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_care_cards` | none | `CareCardsView`: `{ looked_at, write_lock, cards: CareCard[] }` |
| `cmd_care_status` | `request: { card?: "card:LABEL", refresh?: bool, deep?: bool, keys?: string, firmware_repo?: "owner/name" }` | `CareStatusView`: `{ looked_at, write_lock, online, latest, cards: CardStatus[] }`; progress on `games://progress` (`operation: "care_status"`, stages `online` and `card`) |
| `cmd_firmware_latest` | `request: { refresh?: bool, firmware_repo?: "owner/name" }` | `FirmwareLatestView` |

`card` empty means every attached card; a label that no card has is `not_found`, a label two cards share is `refused` (nothing is guessed). `refresh`
asks GitHub and NinUpdates with conditional requests; without it the network is **never** used and the last cached answers are shown with their age
(`online.state: "cached"` or `"not_checked"`). Offline with `refresh` the cache is used and `online.state` is `"offline"`. `deep` also reads the system
software of the card's emuMMC and of its firmware folder; it needs the console keys (the GUI commands find the file themselves, the front end never sends a
path) and read access to the card, and a thing that cannot be read says why (`firmware.installed_note`) instead of failing the call.

`write_lock`: `{ main_card_write_allowed: true, main_card_label: "SWITCH SD", note }` (true since 2026-12-03). The main card is listed and read like any card; it is `writable: false`
with `writable_reason: "main_card"` only if the testing lock in `core/guard.rs` (one function, `main_card_write_allowed`) is on; every write path asks that one function.

**`CareCard`**

```json
{ "id": "card:SWITCHTEST", "label": "SWITCHTEST", "device": "/dev/sdb", "model": null, "mount": "/run/media/me/SWITCHTEST",
  "size_bytes": 62534975488, "total_bytes": 31200000000, "free_bytes": 20100000000,
  "role": "test_card", "kind": "switch_card", "evidence": ["atmosphere_folder", "emummc_partition", "hbmenu", "hekate_folder"],
  "kind_reason": null, "file_system": "fat32", "is_main": false,
  "writable": true, "writable_reason": null, "readable": true,
  "facts": {
    "atmosphere": { "folder": true, "package3": true, "version": "1.12.2", "supports_up_to": "23.5.0", "git_revision": "4e3f3703", "read_from": "package3_header" },
    "hekate": { "folder": true, "present": true, "version": "6.5.5", "read_from": "payload_header", "payload": "bootloader/update.bin",
                "payloads": [ { "path": "bootloader/update.bin", "size_bytes": 110208, "version": "6.5.5", "role": "start_up" },
                              { "path": "hekate_ctcaer_6.5.5.bin", "size_bytes": 110208, "version": "6.5.5", "role": "extra" },
                              { "path": "atmosphere/reboot_payload.bin", "size_bytes": 110208, "version": "6.5.5", "role": "restart" } ],
                "update_bin": true, "nyx_bin": true, "nyx_version": "1.9.5", "stale_payloads": false },
    "hbmenu": true, "emummc": { "kind": "partition", "enabled": true, "files": null, "problem": null, "nintendo_present": true, "can": ["list_games", "install_games", "update_system", "restore_image"] },
    "firmware_folder": { "present": false, "nca_files": 0, "other_files": 0, "bytes": 0 },
    "sigpatches": { "static_patches": true, "sys_patch": true, "kind": "both", "folders": ["es_patches"] } },
  "looked_at": "2026-11-28T18:02:11Z" }
```

`id` is `card:LABEL` or `null` for a card with no label. `kind` is what is ON the card: `switch_card` (an `atmosphere/`, `bootloader/` or `emuMMC/` folder, an emuMMC
partition, `hbmenu.nro`, a Hekate payload, SX OS files, or the console's own `Nintendo/` or `switch/` folders: `evidence` lists which), `blank` (only operating system
leftovers), `needs_format` (no file system, or a blank card formatted as something other than FAT32: `kind_reason` `no_file_system` or `not_fat32`), `data_card`
(the person's own files, no Switch folders), `rcm_loader` (a tiny disk with no Switch folders) or `not_mounted` (plugged in but its file system is not open here: nothing
was read, nothing is guessed). The label never decides the kind. `evidence` words: `atmosphere_folder`, `hekate_folder`, `hekate_payload`, `emummc_folder`,
`emummc_partition`, `hbmenu`, `sxos`, `nintendo_folder`, `switch_folder`, `own_files`. `writable_reason` is `main_card`, `not_mounted`, `needs_format`,
`not_a_switch_card` or `payload_dongle`; `writable` never means "a write is possible now" (the plan and the card writer still check everything), only "this app may change
this card". `facts.atmosphere.read_from` is `package3_header`, or why there is no version: `not_on_card`, `package3_missing`, `package3_unreadable`, `package3_too_short`,
`package3_unknown_layout`; `facts.hekate.read_from` is `payload_header`, `file_name` (a hint only), `not_on_card`, `unreadable` or `unknown_layout`. `facts.hekate.payloads[]` lists every Hekate payload copy, each with its
`role`: `start_up` (`bootloader/update.bin`, the copy Hekate starts itself from), `restart` (`atmosphere/reboot_payload.bin`, listed only when it carries Hekate's version stamp: another payload there is the person's own and is not Hekate's)
and `extra` (a `hekate_ctcaer_*.bin` in the main folder). `facts.hekate.version` is the start-up copy's (as before); `nyx_version` is the Nyx stamp read at 0x9C of `bootloader/sys/nyx.bin` (null when the file is missing or
carries no readable stamp). `facts` is `null` when the card is not readable.

**`CardStatus`** (one per card; `card` is the `CareCard` above)

```json
{ "card": { "...": "CareCard" },
  "start_up": {
    "atmosphere": { "status": "behind", "installed": "1.12.1", "latest": "1.12.2", "supports_up_to": "23.0.1", "latest_supports_up_to": "23.5.0" },
    "hekate":     { "status": "behind", "installed": "6.3.1", "latest": "6.5.5", "supports_up_to": null, "latest_supports_up_to": "23.5.0",
                    "set": { "state": "behind", "proof": "versions", "newest": "6.5.5", "newest_nyx": "1.9.5", "nyx": "1.7.0", "oldest": "6.3.1", "copies": 3, "menu_checked": true,
                             "old": [ { "path": "bootloader/sys/nyx.bin", "part": "menu", "found": "1.7.0", "newest": "1.9.5", "how": "version" },
                                      { "path": "hekate_ctcaer_6.3.1.bin", "part": "extra_copy", "found": "6.3.1", "newest": "6.5.5", "how": "version" } ] } } },
  "firmware": {
    "installed": null, "installed_note": "not_asked",
    "folder": { "present": false, "nca_files": 0, "other_files": 0, "bytes": 0 }, "folder_version": null,
    "verdict": { "code": "no_installed_version", "message": "The newest firmware Atmosphere and Hekate support is 23.5.0. ...",
                 "stay_on": null, "official_latest": "23.5.0", "have": null, "have_from": null, "wanted": "23.5.0",
                 "supported_max": "23.5.0", "supported_now": "23.0.1", "limited_by": null, "recommended": "23.5.0",
                 "source_behind": false, "start_up_update_first": true, "folder_missing": true, "atmosphere_too_old_for_have": false } },
  "contents": { "themes": [ { "title_id": "0100000000001000", "name": null } ], "themes_switched_off": 0, "theme_guard": false,
                "sysmodules": [ { "title_id": "420000000000000B", "name": "sys-patch", "enabled": true, "switched_off": false } ] },
  "record": { "state": "none", "path": "switch/switch-sd-mgr/installed.json", "tool": null, "version": null, "items": [], "problems": [] },
  "libget": { "present": true, "folder": "switch/.get", "repos": [ { "name": "Default Repo", "url": "https://switch.cdn.fortheusers.org", "type": "get", "enabled": true } ], "packages": [], "problems": [] },
  "issues": [ { "code": "atmosphere_behind", "category": "out_of_date", "severity": "advice", "item": "atmosphere",
                "what_happened": "Atmosphere on SWITCHTEST is 1.12.1; 1.12.2 is the newest.",
                "still_safe": "Everything on the card keeps working as it is.",
                "what_to_do": "Update Atmosphere (and Hekate) before the console's firmware is updated." } ],
  "summary": { "out_of_date": 2, "missing": 1, "unknown": 1, "attention": 1, "problems": 0, "plan_hint": "make_current" } }
```

* `start_up.*.status`: `current`, `behind`, `ahead`, `unknown_version` (on the card, version unreadable), `latest_unknown` (nothing to compare with: not checked online) or `not_on_card`
  (a neutral state, never an error: a test card may legitimately have no Atmosphere). `supports_up_to` of Hekate comes from the release notes of the release the card's version matches, when that release was among the ones looked at.
* `firmware.verdict.code`: `unknown_latest` (the newest official version is not known: offline with nothing cached, or not asked), `unknown_support` (what the latest Atmosphere and Hekate support could not be read),
  `up_to_date`, `update_ready`, `no_installed_version` (the card has no emuMMC to read and no readable folder version: the newest usable version is still named), `ahead_of_support` (the card's firmware is above
  what any Atmosphere and Hekate support). `stay_on` is set exactly when a newer official version exists that the limiting project does not support yet (`limited_by`: `atmosphere` or `hekate`); the sentence is
  "A newer firmware (24.0.0) is out, but Atmosphere does not support it yet. Stay on 23.5.0 for now." `wanted = min(official_latest, supported_max)`, `supported_max` the lower of what the latest Atmosphere and the latest Hekate
  support, `supported_now` the lower of what the ones ON the card support, `recommended` the newest version the firmware source offers that is not above `wanted` and has a published SHA-256 (`source_behind` when that is below
  `wanted`). `installed_note` (when `installed` is null): `not_asked`, `no_emummc`, `keys_missing`, `unreadable`.
* **Hekate is one status, built from every file** (`start_up.hekate`, `core/carehekate.rs`, docs/DESIGN_SD_CARE.md section 35). `set` judges each copy that matters against the newest release: `state` (`current`, `behind`, `not_checked`
  when there is no newest release to compare with), `proof` (`files` when the release's file list was remembered by an earlier plan and every other `bootloader/` file was compared byte for byte, else `versions`), `old[]` (`path`, `part`:
  `start_up_copy`, `restart_copy`, `extra_copy`, `menu` (Nyx) or `support_file`; `found` and `newest` versions when the file carries one; `how`: `version`, `files` or `missing`), `oldest` (the lowest payload version: what the card's Hekate really
  is, and what `installed` and `supports_up_to` use), `nyx`, `newest_nyx` (from the release's name; null when it does not say) and `menu_checked`. `status` is `behind` when `set.old` is not empty, even when the payload Hekate starts from is the newest;
  `current` only when every copy agrees; the My SD tile, the Homebrew list, the plan and the findings all read this one status. `latest.hekate.nyx` is the Nyx version of the newest release.
* `issues[].category`: `missing`, `out_of_date`, `attention`, `unknown`; `severity`: `info`, `advice`, `warning`, `problem`; every issue has the three plain parts. Codes: `card_blank`, `card_needs_format`, `card_not_mounted`, `card_unreadable`,
  `atmosphere_missing`, `atmosphere_package3_missing`, `atmosphere_version_unknown`, `atmosphere_behind`, `atmosphere_ahead`, `hekate_missing`, `hekate_files_incomplete`, `hekate_version_unknown`, `hekate_version_from_name`,
  `hekate_behind`, `hekate_stale_payloads`, `firmware_update_ready`, `firmware_newer_not_supported`, `firmware_ahead_of_support`, `firmware_not_compared`, `atmosphere_too_old_for_firmware`, `firmware_folder_missing`,
  `sigpatches_both`, `sigpatches_static_will_break`, `themes_need_switching_off` (a warning that names the consequence in advance when a system change is coming), `record_none`, `record_unreadable`, `record_newer_format`.
* `summary.plan_hint`: `make_current` (something is behind or missing), `set_up` (a blank card), `needs_format`, `nothing` or `look_only` (not a Switch card). It says what is needed; `card.writable` says whether this app may do it.
* `record.state`: `none`, `ok`, `unreadable`, `newer_format`, `too_large`; `libget` is the Homebrew App Store's own folder (`switch/.get`). The formats are in `docs/FORMATS.md` ("Reading the card").
  `items[]` of the record: `{ id, origin: { kind, repo, name }, version, installed_at, files, left_alone }`.

**`online`** (also in `FirmwareLatestView`): `{ state, checked_at, age_seconds, requests, failed, notes[], message }` with `state` `checked` (every source answered now), `partial` (some did; the rest come from
the cache), `offline` (asked, nobody answered: the cache is used, or nothing is known), `cached` (not asked, the cache was used) or `not_checked` (not asked, nothing cached). `checked_at` is the oldest answer used.

**`latest`** (once per result): `{ official_firmware: { version, published, source: "ninupdates_feed" } | null, atmosphere: { release, published, supports_up_to, read_from: "ams_api_version.h@1.12.2", headers_disagree } | null,
hekate: { release, published, supports_up_to | null, read_from } | null, firmware_source: { repo: "THZoria/NX_Firmware", kind: "github_releases", versions, newest: [{ version, published, verified_digest }] } }`.

**`FirmwareLatestView`**: `{ looked_at, online, official, atmosphere, hekate, supported_max, wanted, limited_by, recommended, source_behind, firmware_source, message }` (the same objects, no card).

Online sources (docs/FORMATS.md): the NinUpdates feed, the two Atmosphere source headers at the latest release tag, the Hekate release notes ("Latest HOS supported"), the firmware source's stable releases. Key files (`prod.keys`,
`PRODINFO`, certificates) are filtered out of every listing and are never downloaded; the care commands download nothing. No version list is built in anywhere.

**Phase 2 additions (2026-11-28, all additive).**

*Online facts that survive GitHub's limits.* `online` gains `limited_until` (RFC 3339, the time before which a host that said "slow down" is not asked again) and `limited_host`, and `state` gains `limited` (asked, a host was limiting and nobody else answered: the last good answers are used). GitHub is asked through its web feeds
(`https://github.com/<owner>/<repo>/releases.atom`) and raw files first, its API second (the API is the first choice only for the firmware source, which needs the archives' digests); an unreachable list falls back to the header on the main branch
(`ams_api_version.h@master`) or the catalogue's version for Hekate. HTTP 429, and 403 with `X-RateLimit-Remaining: 0` or a `Retry-After`, are never retried: the host and the time (`Retry-After`, else `X-RateLimit-Reset`, else 30 minutes, never more than a day) are written in
the cache (`limits` in `care-online.json`) and every later look inside that time makes no request to that host and says "GitHub is limiting requests from this computer. Try again at 18:42. The answers shown are from 3 hours ago." An answer confirmed less than two minutes ago is not asked again, however often Look again is pressed. `GITHUB_TOKEN`, when the person set it, goes only to GitHub's hosts (the downloader gives every other host a client with no token). Approved hosts added: `switch.cdn.fortheusers.org`, `switchbru.com`.

*The apps group.* Each `CardStatus` gains `apps`:

```json
{ "state": "ok", "catalogue": { "available": true, "from": "appstore", "packages": 518 },
  "counts": { "current": 9, "behind": 2, "not_installed": 4, "unknown": 2, "ahead": 0, "by_hand": 1 }, "truncated": false,
  "items": [ { "id": "sys_patch", "name": "sys-patch", "summary": "...", "category": "tool", "author": null, "license": null, "project_url": null,
      "kind": "module", "status": "behind",
      "installed": { "version": "1.6.2", "read_from": "record", "path": null },
      "latest": { "version": "1.6.3", "from": "github", "updated": "2026-11-20" },
      "origins": [ { "kind": "builtin", "name": null }, { "kind": "appstore", "name": "sys-patch" } ],
      "tracked_by": "record", "recommended": true,
      "icon": { "kind": "nro", "path": "switch/Checkpoint/Checkpoint.nro", "name": "Checkpoint", "letter": "C" },
      "reason": { "code": "update_ready", "message": "sys-patch is 1.6.2 on the card; 1.6.3 is the newest." } } ] }
```

`apps.state` is `ok` or `not_read` (the card's files could not be read: nothing is claimed). Items are the starter apps (the owner's 49, names without emoji) merged by canonical id with the Homebrew App Store catalogue (one row, both origins), plus every catalogue app and every `.nro` or `.ovl` below `switch/` found on the card that no starter claims (`by_hand`);
Atmosphere and Hekate are the start-up files group's, never apps. `status`: `current`, `behind`, `not_installed`, `different` (the versions differ and cannot be put in order: free-text versions, dates, a letter suffix; the engine never claims "newer" it cannot prove), `version_unknown` (installed, the version cannot be read), `latest_unknown` (installed, nothing to compare with because nothing was checked online),
`ahead`, `by_hand`. Items arrive ordered by need (needs a look, update ready, newer, not on the card, up to date, by hand). Evidence of an install, strongest first: the card's record, libget's records, an app file at the catalogue's recorded path or whose own NACP name is the app's, a background module's title id under `atmosphere/contents`; the version comes from the same place (the record, libget, the file's NACP, a background module's own `toolbox.json` `version`, or the cached package whose every file is byte-identical on the card). `installed.read_from` is `record`, `libget`, `nro`, `file_name`, `toolbox`, `files` or `title_id` (a module whose version cannot be read). `kind` is `app`, `overlay`, `module` or `payload`: a **boot payload** (a `.bin` the console's RCM mode starts, kept in `bootloader/payloads/`) has no label inside it, so an app of the list that is a payload is found by the file's name (`TegraExplorer-Ext.bin` is Tegra Explorer, `Lockpick_RCM_Pro.bin` is lockpick_rcm; exact names first, then a name that contains the other when both have seven letters; one file is never two apps' and Atmosphere's, Hekate's and the restart payloads and `*updater*` files are nobody's), with `installed.path` the payload, `read_from: file_name` and `version_unknown` ("on the card as a boot payload ... its version cannot be told") until the content proves it: the card's file byte for byte a remembered package's `.bin` (under whatever name) makes it that version (`read_from: files`, `current` or `behind`). It is never `not_installed` while the file is there; the plan treats it like any app (another build is kept, with the offer to use the newest build). `tracked_by` is `record` or `libget` when the card's own records know it. `reason.code`: `up_to_date`, `update_ready`, `not_on_card`, `newer_than_list`, `version_differs`, `version_unreadable`, `latest_unknown`, `by_hand`, plus the codes the content proof adds: `files_identical`, `files_differ`, `different_build`, `comes_with`. Files a known app ships next to its main one (Breeze's `switch/breeze/` folder and `reboot_to_hekate.nro`, Ultrahand's companion app) are never listed as apps of their own.
The latest release of an installed app the catalogue does not carry is asked for one repository at a time (feed first, API second, cached, only for apps found on a card). `summary` gains `apps_behind` and `apps_not_installed`; `plan_hint` is `make_current` when an app is behind. The workspace manifest is never read.

*Progress.* `care_status` reports on `games://progress` with `operation: "care_status"`: stage `cards` (`message` "Reading <card>" or "Reading the apps on <card>", `found: { cards, apps }`: the app files seen so far; `done` and `total` only with more than one card), stage `online` (`done`/`total` lookups, `found: { checked }`, one `discovered` item per lookup with `id` `official`, `catalogue`, `atmosphere`, `hekate`, `firmware` or `app:<repo>` and a plain `label`), stage `card` ("Comparing <card>").

*`icon_get`* (`cmd_icon_get { request: { kind, card?, path?, name?, network? } }`, MCP tool `icon_get`, `games icon-get --kind nro --card card:LABEL --path switch/App/App.nro`): one icon as `{ kind, key, found, data_url, source, reason }`. `kind` `nro` reads the icon inside an `.nro` or `.ovl` on a card (read-only; only these two extensions, only a path below the card root; the main card may be read) and caches it under `<cache>/switch-sd-mgr/icons/apps/` keyed by the file's identity (path, size, date); `kind` `catalog` gives the store's picture for a package name (`icons/catalog/`) and downloads it (one small PNG, at most 1 MiB, checked by its magic bytes) only when `network` is true. No icon in the file, a file that is not a picture or an uncached store picture without `network` is `found: false` with a `reason` (`no_icon_in_file`, `not_downloaded`, `not_in_catalogue`, `unreadable`), never an error. The mime type is read from the bytes (`image/png` or `image/jpeg`).

*`catalog_list`* (`cmd_catalog_list { request: { query?, category?, recommended_only?, offset?, limit?, refresh? } }`, MCP tool `catalog_list`, `games catalog-list --query ultra --limit 20`): the starter list merged with the Homebrew App Store catalogue as `{ looked_at, online, source, available, total, matched, offset, items: CatalogRow[], categories: [{ id, count }] }`; a row has `id`, `name` (no emoji), `summary`, `author`, `category`, `license`, `version` and `updated` (the store's free text), `downloads`, `bytes`, `recommended` (in the starter list), `project_url`, `origins` (`builtin`, `appstore`), `icon_name` (for `icon_get`) and `letter`. Order: recommended first, then by name; `limit` is 100 by default and at most 200; the category counts are those of the search before the category filter. The network is used only with `refresh` (one conditional request, at most every two minutes, the mirror `switchbru.com` as the second choice); offline the last copy is shown with its age. Nothing is installed or written.

*My Games read in stages.* `installed_titles` (the progress of `cmd_games_installed`, unchanged result) now reports `read` ("Reading the console's list": `found: { games, archived, updates, extras }` and one `discovered` item per installed game, `label` the application id (a stand-in), `data: { stage: "list", storage: "card"|"console"|"both", update_version, extras }`), `metadata` ("Reading names and icons": `done`/`total` over installed games and one `discovered` item per game with `data: { stage: "names", name, publisher, display_version, icon_path }`) and, only when archived games exist, `remembered` ("Reading remembered names", `done`/`total` archived games, finished by a second event with `done = total`). `Discovery` gains the optional `data` (any JSON).

The deeper `deep` read is **unverified against a real card** (it reuses `firmware_status` and the folder reader, which are tested elsewhere); the byte layouts behind the rest were checked by reading the real `SWITCHTEST` and `SWITCH SD` files and a file copy of a card (read only) and are replayed as hex in the unit tests; the engine's own live read of the real cards is the ignored test `real_card_versions` (it prints versions only) and `games care-status --card card:SWITCHTEST`, which the owner or a lab runs on the laptop (no build was made there).

### Card care, writing: `care_plan`, `care_build`, `care_apply`, `care_verify`, `care_undo`, `care_runs`, `firmware_fetch`

Phase 3 of `docs/DESIGN_SD_CARE.md` ("Make this card current", the first file-level write path of the care design). The same JSON on every face: MCP tools of those
names (`care_build`, `care_apply` and `care_undo` exist only with `--allow-write`), `switch-sd-mgr games care-plan`, `care-build`, `care-apply`, `care-verify`,
`care-undo`, `care-runs`, `care-leave-alone`, and the Tauri commands `cmd_care_plan`, `cmd_care_build`, `cmd_care_apply`, `cmd_care_verify`, `cmd_care_undo`, `cmd_care_runs`, `cmd_care_leave_alone`, `cmd_firmware_fetch` (all take
`request: { ... }`). One card at a time, named `card:LABEL`; the main card (`SWITCH SD`) is refused by every writing step through the one switch in `core/guard.rs`
(`WritableCard::open`, called in exactly one place in `core/api.rs`, `open_writable`; a repository test fails otherwise).

| Step | Command | Request | Writes |
| --- | --- | --- | --- |
| 1 plan | `care_plan` | `{ card, refresh?, items? (CLI/MCP: only), include_missing_startup?, include_recommended?, leave_alone?, replace? (array of app ids; CLI/MCP: `--replace <id>`, repeatable), remove? (array of app ids to take off the card; CLI/MCP: `--remove <id>`, repeatable; GUI `cmd_care_plan` takes the same `remove`), tidy? (array of card tidy-ups, `static_patches` and `empty_folders`; CLI/MCP: `--tidy <name>`, repeatable or comma separated; GUI `cmd_care_plan` takes the same `tidy`), switch_off_themes? (CLI/MCP: themes auto, always, never), allow_unproven? }` | nothing (the plan is saved on this computer under its hash) |
| 2 build | `care_build` | `{ card, confirm: plan_hash }` | this computer only: downloads, staged files |
| 3 apply | `care_apply` | `{ card, confirm: plan_hash }` | the card's files, through the journal; the old files go to `~/switch-sd-backups/care/<run>/` |
| verify | `care_verify` | `{ card, run? }` | nothing |
| undo | `care_undo` | `{ card, confirm: run id }` | the card's files |
| runs | `care_runs` | `{ card }` | nothing |
| leave alone | `care_leave_alone` | `{ card, item, stop?, dry_run? }` (`item`: `atmosphere`, `hekate`, `system_software` or an app id) | the card's install record only (journaled; `care_undo` puts it back) |

**The selection (2026-12-02).** `care_plan` takes the ids to include as `items` (CLI/MCP `only`, repeat the flag) and the ids to leave out of THIS plan as `leave_alone`; the CLI/MCP spelling is `care-plan --only atmosphere --only hekate --leave-alone checkpoint`. The plan answers with `choices`, everything that can be ticked for the card whatever this plan includes: `[{ id, name, kind: startup|app|system, from, to, selected, left_alone, left_alone_saved, locked, required_by: [id], why, unordered }]`. `unordered: true` marks an app whose installed version and the newest cannot be put in order (status `different`), or whose installed version cannot be read (`version_unknown`): "update everything" never ticks it, and asking for it by name (`items: [id]`) plans it as the person's own choice: the download is proven like any other, every program file that differs is replaced (boot modules too: it is exactly the version the person asked for), their settings never are, and the plan does not stop at the numbers it cannot prove. Plan again with `items` set to the ids that stay ticked (asking for exactly the ticked ids gives the same `plan_hash` as the default plan, so the hash that was shown is the one that is confirmed). Every step also has `required_by` and `why`. **The dependency rules** (`core/carecurrent.rs`): (1) the Home Menu `themes` step is never a choice: `required_by` is `["atmosphere"]` (or `["system_software"]` when only the firmware changes, or empty with `themes: always`); with Atmosphere not in the plan the themes step is absent and a calm warning `themes_stay_on` says so. (2) On the emuMMC route, when the firmware is in the plan and the card's start-up files (`supports_up_to` below the version being installed) are behind, they are PULLED IN with it (`required_by: ["system_software"]`, the choice is `locked`, and a warning `startup_first` names them); when they are in the plan already they are only locked. A start-up file that is left alone (or that cannot be fetched) leaves the plan refused with `update_startup_first`, in three parts; nothing is half planned. The Daybreak (folder) route keeps its warning only. (3) `left_alone` (this plan) and the card's remembered `left_alone` are never planned, even when named in `items`; a remembered one is `left_alone_saved: true`. `items: []` is a plan that does nothing (`executable: false`) with every choice listed unticked.

**Removing apps (2026-12-21).** `care_plan` with `remove: [ids]` (ids as the Homebrew screen shows them; CLI `care-plan --remove sys_ftpd --remove ftpd_legacy`, a comma inside one value also splits) plans taking apps OFF the card, as part of the same plan, build, apply, verify and undo path. Each removable app is one step `{ kind: "app", action: "remove", from: <installed version or null>, to: null, bytes: null, note, recorded_files, changes: [{ path, action: "remove" }], changes_total, kept: [path] (a path ending in `/` is a folder; at most 80), kept_total, why }`; `sentence` gains `removes` (apps) and `freed_bytes`. `why` is set when something that stays would stop working (also a `remove_breaks_dependants` warning: the Overlay Loader or the overlay menu with overlays on the card). Only files PROVEN to be the app's are listed (the install record with the checksums the card still has, the Homebrew App Store's list, byte for byte a file of a remembered package, the app's own program file, a background module's own files under `atmosphere/contents/<its own title id>/`, known companion files); settings, saves, `config/<app>/`, changed files and every other app stay, and Atmosphere, Hekate, system software, themes, boot-menu entries and games are never removed. With no `items`, a plan that has `remove` plans only the removals (no default updates are added). Refusals: a whole-plan error `remove_and_change` (an id in `remove` and in `items`/`replace`), and per id in `left_out` (three parts, `item` is the id): `remove_not_allowed`, `remove_unknown`, `remove_not_installed`, `remove_left_alone`, `remove_unprovable` ("I cannot tell which files belong to X, so nothing was removed."). The plan hash covers every file and its checksum plus the settings that must stay, so a card that changed refuses the stale plan (`card_changed`). `care_build` re-checks each file against the plan and stages one `Op::Remove` per file (and the record without the app); `care_apply` saves every file first; `care_undo` puts them back byte for byte. `care_verify` items of a removal have `state: "removed"` (every file gone) or `still_there`, the kept settings are checked on the card as well (a missing or changed one is a mismatch), and the apply summary says "Done. N apps removed ...". Empty folders are left in place (the writer has no folder step). A nearly full card still needs the writer's 4 MiB margin free.

**Card tidy-ups (2026-12-23).** `care_plan` with `tidy: ["static_patches", "empty_folders"]` (CLI `care-plan --tidy static_patches --tidy empty_folders`, a comma inside one value also splits; GUI `cmd_care_plan` takes `tidy`) plans tidying the card through the same plan, build, apply, verify and undo path as a removal. With no `only` it plans ONLY the tidy-up. Each tidy-up is one step `{ id: "static_patches" | "empty_folders", name: "Old signature patch folders" | "Empty folders left by removed games", kind: "cleanup", action: "remove", note, changes: [{ path, action: "remove" }] (files first, then folders; a path ending in `/` is a folder), changes_total, kept: [path] (what stays in the same parents, a folder ends in `/`), kept_total }`; the sentence says what is removed in words (`sentence.removes` counts apps only, `freed_bytes` includes the patch files). `static_patches` removes ONLY what is a documented signature patch (`docs/FORMATS.md`, "Signature patches": the folders `es_patches`, `nfim_ctest`, `nifm_ctest`, `nim-prodinfo-blank-fix` in `atmosphere/exefs_patches`, `fs_patches`, `loader_patches` in `atmosphere/kip_patches`, and the file `bootloader/patches.ini`), and only while sys-patch is installed; every file below those folders is removed (saved first), each folder left empty is removed deepest first, and the parent (`atmosphere/exefs_patches`, `atmosphere/kip_patches`) goes only when nothing else is left in it (the person's own patches, such as `bluetooth_patches`, `hid_patches` or `SaltyNX_Fixes`, are never touched and are listed in `kept`). `empty_folders` removes the empty hash folders directly below `Contents/registered` of the emuMMC's OWN Nintendo folder (`nintendo_path` of `emuMMC/emummc.ini`), with the same definition of "empty" as Card health; only a card whose games this app can change (`facts.games.can_change`). Refusals are `left_out` notes in three parts: `tidy_nothing` (nothing to remove), `tidy_no_sys_patch` (the signature patches are the card's only ones), `tidy_console_storage` (the empty folders belong to the console's own storage and this app does not change games it cannot reach), `tidy_games_unknown`, `tidy_odd_entry` (a link or unreadable entry in a signature folder), `tidy_too_big`, `tidy_unsupported_layout`; plan-level refusals are `tidy_unknown` (a value that is not one of the two) and `tidy_and_change` (a tidy-up together with `only`, `replace` or `remove`). The build adds one operation per file (`action: "remove"`) and one per folder (`action: "remove_folder"`, in `care_build`'s `ops`; `folders_removed` counts them; a folder operation re-checks the folder holds nothing but what the run removes first). `care_apply` returns `folders_removed` and `care_undo` returns `folders_restored` (the folders made again); `care_verify` reports each tidy-up as an item with state `removed` or `still_there`. A folder that gained content after the plan refuses the whole apply before any write (`card_changed`, three parts); the writer never removes the card root, a top-level system folder, `Nintendo`, `Contents/registered` itself, or anything but an empty folder of the two kinds above.

**`care_leave_alone`** remembers (`stop: true` forgets) "leave this one alone" in `switch/switch-sd-mgr/installed.json`: the item must be on the card (an app that is not there is refused), the record must be readable and not from a newer app, and an item the record does not know gets a bare entry (the flag only: no version, no files) that is removed again when the flag is cleared. It returns `{ card, item, name, leave_alone, changed, dry_run, undo_id, summary }`; `changed: false` means it already was so and nothing was written. The write is one journaled `Put` of the record (old bytes checked and saved first), so `care_undo` with `undo_id` puts it back. `care_status` carries it as `start_up.<id>.left_alone`, `apps.items[].left_alone`, `apps.counts.left_alone` (counted apart from `behind`) and `firmware.left_alone`; a left-alone thing has no `*_behind` finding and is not in `summary.apps_behind`.

**`CarePlan`** (`care_plan`): `{ plan_hash, card, executable, sentence: { updates, adds, moves, removes, freed_bytes, bytes, themes_switched_off, system, themes_because: atmosphere|system_software, text }, steps: [{ order, id, name, kind: startup|app|system|cleanup,
action: update|install|remove|place|quarantine|none, from, to, bytes, origin: { kind: builtin|appstore|github, repo, name, host }, proof: sha256|md5|none, asset, note, themes: [{ title_id, name }],
recorded_files, changes: [{ path, action: create|replace|remove }], changes_total, moves: [Move], required_by: [id], why, kept: [path], kept_total }], choices: [{ id, name, kind, from, to, selected, left_alone, left_alone_saved, locked, required_by, why, unordered, applicable, skipped: Note|null }], moves: [{ item, name, from, to, folder, proof: record|nacp|chosen, why, text }], downloads: [{ item, name, host, bytes, proof }], themes: [{ title_id, name }], space: { needed_bytes, free_bytes, over_by_bytes, fits, estimate }, left_out: [Note],
kept: { left_alone, current }, refusals: [Note], warnings: [Note], firmware: null | { version, asset, bytes, host, repo, folder, replaces_files, left_alone, checks, console_changes: false, daybreak: [string] }, games: { separate, note }, undo: { kept_on, until }, card_identity: { label, size_bytes, model }, online, looked_at }`.
A `Note` is `{ code, item, name, what_happened, still_safe, what_to_do }` (the three plain parts) plus two optional keys that are ABSENT (not null) when they do not apply: `replace_id` (string: on a `different_build` or `files_elsewhere` note about an app, the id to put in the next plan request's `replace` to use the newest build instead) and `clue` (string: a plain sentence about the dates of the card's differing files against the newest release's date, for example "Your file is dated 17 June 2026; the newest release is from 19 December 2026, so yours was made before it."; "... so yours is dated after the release, so it may be a newer or a copied build." when the file is newer; only the file's date when the release's is not known; absent when no file's date can be read). The clue is a hint for the person and is never used to decide anything: files copied by other tools get new dates.
**Install and build.** `care_build` downloads what the plan names (default online, through the approved-host downloader, resumable cache) and refuses anything that does not match the plan's proof (size, SHA-256 or the store's MD5, a full read of the archive); `offline: true` (CLI `--offline`) uses only files already on this computer and says so plainly (`not_downloaded`). Only the card write is guarded by the confirmation. A store package is proven by its MD5 only, and the build report says so. The plan stages small installs (host says under 20 MB) like updates, so a new install lists its `changes` and the real size; a larger one is left unstaged and the plan says "size not measured" (`warnings`, `space.estimate: true`).
**Content-proven currency.** A package is current when its files are byte-identical to the card's, whatever the version labels say (a program's own label may never be bumped, and the store and the file may count
in different schemes: `1.0.14` against `1.14`). The plan stages each candidate package on this computer (small ones are downloaded, proven and cached; one over 64 MB is not, and the plan says so) and compares
every file by hash: an identical package is left out as `files_identical` ("already current: its files are identical to the newest version"), the counts, the sentence and the plan hash follow the net result, and a plan
with nothing left says "Nothing to change: everything checks out." and is not `executable` (no apply). Each step's `changes` is the exact net list of files it would add or replace (at most 80 shown; `changes_total` is exact).
Program files are replaced only when the install record proves they are the app's own, or a trusted comparable version proves the card's older (Atmosphere and Hekate: `package3` and the payload's own block);
otherwise they are kept and the plan says `different_build` (left out when nothing else changes, a warning when the rest of the update goes ahead; its `what_to_do` offers "Use the newest build", and `replace_id` names the id for it). A version counts as trusted when it was read from the card's own content: the module's own `toolbox.json`, or the package's files byte for byte (`installed.read_from` is `toolbox` or `files`; `record`, `libget`, `nro`, `title_id` and `file_name` are not, because a record says what was installed and a program file the person changed afterwards still carries the old version in it): an app with a trusted version that is provably older has its boot files replaced like its other program files, and so does an app whose differing file is byte for byte the same file an OLDER remembered version of that app shipped (the status and the plan use the same rule, so an app the status calls behind is planned). **The person's choice (`replace`).** `replace: [id]` (CLI `--replace <id>`, MCP `replace`) makes the plan want those apps whatever their status says (an app that is not on the card, one newer than the list and one found by hand have nothing to replace and are ignored): every program file that differs from the newest package is replaced (their settings, the files the store says to write once and anything the card lacks that the package did not newly introduce are still left alone), with the same safety as any replaced file (the plan is shown first with a `replace_chosen` warning in three parts, the build saves each old file's bytes first, Undo puts each back). A thing left alone is still never planned. For `atmosphere`, `hekate` and `system_software` it changes nothing and the plan says `replace_not_allowed` in `warnings` (their versions are proven by their own files); an id the app does not know is `unknown_item` in `left_out`. Boot files (`atmosphere/contents/**`, `bootloader/**`, `sept/**`, `atmosphere/*.bin|*.kip`, root `*.bin`)
are replaced only for Atmosphere or Hekate with a proven version (or by the record's proof). On an update a missing file is added only when the record shows the package newly introduced it, never otherwise (no sample files);
a fresh install adds everything. `sentence.bytes`, each step's `bytes` and the downloads use the real size of the staged download, and `space.estimate` is true only when an item was not staged.
**Layout moves (`moves`).** An installed app none of whose package files are on the card (an older release kept the program loose in `switch/`, the newest keeps it in a folder of its own) is a MOVE when its one old program file is proven to be the same app, and is otherwise left out as `files_elsewhere` (three parts; an update would only add a second copy). The proof, all required: the file is the one the card scan found the app by, an `.nro` or `.ovl` below `switch/` (outside the app's own protected folders), the package has exactly one program file of the same kind with the same file name (any case) below `switch/`, no other app's install record lists the file, and either this app's record names the file with the checksum the card has now (`proof: "record"`) or the name inside the file (its NACP title) equals the one inside the package's program and the authors share a name when both say one (`proof: "nacp"`). The plan lists `moves: [{ item, name, from, to, folder, proof, why, text }]` (also on the step as `steps[].moves`, and `sentence.moves` counts the updates that move), `text` being "Checkpoint 3.10.1 -> 5.3.0: moves to switch/Checkpoint/ and removes switch/Checkpoint.nro". The package's files go in at their new places like a fresh install (the card has none of them), and the build adds one removal of the old program file after every file of the item is put (the writer reads each put back by hash; the removal is saved first, so `care_undo` puts it back exactly); a file that is no longer byte for byte what the plan saw refuses the build (`card_changed`). Nothing else is removed: never a folder, a setting, a save, or any file the package does not replace. **Where nothing proves the old file is the app's (`files_elsewhere`)** the note carries `replace_id` and offers "Use the newest build" when the app knows files of its own on the card: the program file the scan found it by (an `.nro`, an `.ovl` or a boot payload) and the plain files of its background module's folder (`atmosphere/contents/<title id>`, only a title id no other app of the list names; never a settings or configuration file such as `toolbox.json`, never a protected folder, and nothing at all when another app's install record lists one of them). With the id in `replace` the plan goes ahead: the newest files are put in at their places and each of those old files is removed after them (`moves[].proof: "chosen"`, one move per file, the old file's checksum and size checked again by the build, saved first, restored by Undo), with the `replace_chosen` warning; `sentence.moves` counts it too and the sentence says "the build you chose". An app with no file of its own to replace gets the same note without `replace_id` ("nothing safe to replace"). A `.kip` package NEVER replaces an Atmosphere module, chosen or not: the app has files in `atmosphere/contents/<title id>/` and the package starts its program from a Hekate `.kip` without shipping that folder, so the note is `other_packaging` (three parts: the newest package installs this a different way, a Hekate KIP, that does not start by itself; nothing was changed and the module still starts; leave it as it is), with no `replace_id`, and `choices[].skipped` holds it. The card's record then lists the app at its new place and not the old file. The plan hash covers each move (the old file's checksum). The package's program names are remembered next to its file list in `care-packages.json` (`identities`); a list remembered before that is read again from the kept download.
**A store package must be the same thing (identity test).** An entry of the list with `title_ids` is a background module that Atmosphere starts from `atmosphere/contents/<title id>/`, so the Homebrew App Store's package that the entry was matched with (by repository address, else only by name) may stand for it only when it ships files in that folder for one of its ids. The plan checks that on the package's file list (remembered or read from the proven download). A store package that does not (the store's `sys-ftpd` is another project's Hekate `.kip` with a boot entry and sounds) is never the entry's newest version: the plan takes the newest version from the entry's own release (`steps[].origin.kind` is `github`, an ordinary update of the same files, saved first, settings kept, no `moves`) and says so in a warning `store_other_packaging`; an entry with no release of its own is left out as `other_packaging` (the same note as above, no `replace_id`). `care_status` shows the entry's own release as `latest` (`from: "github"`) whenever the store lists ANOTHER GitHub project under the entry's name (the entry has `title_ids`, a release of its own, and the package's project page is a different repository than that release's or its alternative's) and that release is known; its repository is then asked even when the card's version cannot be read, and the card's own version stays `version_unknown` with its reason. Nothing is assumed when either side names no repository. Entries without `title_ids` are not tested.
**Not updated.** `choices[]` gains `applicable` (false when the engine tried to plan the thing and could not) and `skipped` (the three-part note, the same as in `left_out`); such a choice is never `selected` and is not a tick, a thing the files prove current is not a choice at all, and `sentence.text` says "Nothing to update. N things could not be updated (see why below), and nothing was changed." when there is nothing to do but something was skipped (the older "Nothing to change: everything checks out." only when nothing was skipped). Semver build metadata (`1.4.1+r5` against `1.4.1`) is the same version.
A version pair that cannot be ordered is `different` and never "behind" from the numbers alone: only the files decide, and when they cannot be compared (offline, too big) it is left out as `different`.
**The person's files.** `config/**`, `*.ini`, `*.json`, `*.cfg`, `*.conf`, `*.txt` and `G`-mode files that differ from the package are never overwritten unless the install record proves they are unchanged since the previous
install; with no record they are kept ("kept: your settings") and missing ones are added. Programs and other binaries are replaceable. `care_status` uses the cache of package file lists (`care-packages.json`) to
show an installed app as current when its files match, and to fold a package's own files into one row instead of showing them again as an app added by hand. `executable` is false when there is nothing to do or a refusal stands.
The steps are in the order they happen: the Home Menu themes first (when Atmosphere is updated, when firmware is placed, or `themes: always`), then Atmosphere, Hekate, the firmware (`action: place`
when it is asked for, see below; otherwise a line only, `action: none`), then the apps. By default only what is on the card and behind is planned; `items` names exactly what to change, and `include_missing_startup` and `include_recommended` add what is missing. An empty card (`kind: "blank"`: nothing on it but the operating system's own folders) is set up: the plan adds everything missing (Atmosphere, Hekate and the recommended apps) as installs without those two options, with no theme clean-up and no firmware step; `items` still narrows it. Any other kind that is not a Switch card is refused as `not_a_switch_card`.
Left out, never guessed: a download with no published checksum (`unproven`, unless `allow_unproven`), a download that was not looked up (`needs_online`: ask with `refresh`), a version that is not provably newer
(`not_newer`), no source (`no_source`). `plan_hash` covers the card's identity (label, size, model), every step, every download's address and proof, the theme folders' listings, the options that change the
steps, and a digest of the card's own bytes the plan relied on (the record, every file the record names for a chosen item, `atmosphere/package3`, `bootloader/update.bin`).
The plan refuses (errors, three parts, nothing changed): the main card (`main_card`), a card that is not a Switch card, an unreadable or unopened card, a record written by a newer app, a card holding an
update that was stopped half way (`unfinished_run`).

**Firmware (`system_software`, phase 6).** Named in `items` (CLI/MCP `only`), never planned by default (it is a download of about 340 MB). The plan puts the newest system update that the latest
Atmosphere and the latest Hekate both support (`care_status` `firmware.verdict.recommended`; nothing is hard-coded) and that has a published SHA-256 into the card's `firmware/` folder, the folder Daybreak installs from; no emuMMC is assumed. The source is the stable
GitHub releases of `THZoria/NX_Firmware` (`Firmware.<version>.zip`, GitHub's own `sha256:` digest and size on each asset); the repository's file tree (which also holds key files) is never listed or downloaded. The step is
`kind: system, action: place`, `proof: sha256`, `bytes` = the archive size; `firmware` (plan) says the version, the host, how many `.nca` files already in the folder are replaced, what is left alone, the checks, `console_changes: false` and the Daybreak
steps in plain words (Preserve settings, Install FAT32 + exFAT). Left out, with the three parts: `system_software_unavailable` (not looked up, or no verified copy that fits), `system_software_unproven` (no published digest), `already_current` (the emuMMC
already has it), `already_placed` (every file of the release is already in the folder, by hash). Warnings: `firmware_replaces`, `update_startup_first`. `care_build` proves the download with four checks, refusing anything unproven (`unproven`,
`checksum_mismatch`, `size_mismatch`, `archive_damaged`, `key_file`, `unsafe_name`, `not_a_system_update`, `content_mismatch`, `no_space`): (1) the SHA-256 equals the digest GitHub published and the size the size it reported; (2) the zip is complete and every entry
reads to its end with a good CRC; (3) only `<32 hex>.nca` and `<32 hex>.cnmt.nca` files at the top (20 to 2000 of them, at least one content meta, under 2 GB, no folder, link or password, no key-like name such as `prod.keys`, `PRODINFO` or a certificate
anywhere in the archive, no path leaving the folder, no name twice by case) and every file's own SHA-256 starts with its name; (4) it fits the card's free space. The files are unpacked streaming into the staging folder (never the whole archive in memory), then
written to the card under a temporary name, flushed, **read back by hash** and renamed by the one writer. A `.nca` already in `firmware/` that the new set does not have is removed (saved first: the undo puts it back); a file there with the same name and other bytes is replaced
(saved first); every other file or folder in `firmware/` is never touched. The card's record gets `system_software` with every file's hash. Progress: `download` and `prove` carry `found: { bytes, bytes_total }`; `write` carries `found: { files, files_total }`.
Nothing on the console changes: Daybreak does that.

**`FirmwareFetchView`** (`firmware_fetch`, MCP only with `--allow-write`, CLI `games firmware-fetch --confirm <version> [--version V] [--card card:LABEL] [--refresh] [--offline] [--firmware-repo owner/name]`, Tauri `cmd_firmware_fetch`
with `request: { confirm, version?, card?, refresh?, offline?, firmware_repo? }`): downloads (or reuses, when the copy in the downloads folder still matches the digest: nothing is downloaded again) and proves one system update with the four checks, writing only the
downloads folder on this computer, never a card. The version is `confirm` (or `version`); left empty it names the recommended one and asks for the confirmation (`confirmation_required`, with the size and host). A version newer than Atmosphere and Hekate support
is refused. `{ version, asset, repo, host, bytes, sha256, path, reused, files, nca_files, meta_files, unpacked_bytes, checks: [{ id: checksum|archive|contents|space, state: passed|failed|not_checked, detail }], card, free_bytes, wanted, summary, next }`; a failed
check is an error in the three parts, not a failed entry. Putting the files on a card is `care_plan` (`only: [system_software]`), `care_build`, `care_apply`.

**`FirmwarePlaceView`** (`firmware_place`, MCP only with `--allow-write`, CLI `games firmware-place --card card:LABEL [--force] [--plan-only] [--offline]`, Tauri `cmd_firmware_place` with `request: { card, overwrite?, dry_run?, offline? }`): ONE command for the
Daybreak route. It finds the newest firmware that the latest Atmosphere and Hekate both support (the network unless `offline`), plans, downloads and proves it (the four checks above), builds, applies through the journaled writer and re-reads the card. An empty or absent
`firmware/` folder runs straight through. A folder that holds anything is refused in three parts (`refused`, nothing written) unless `overwrite` (CLI `--force`) approves emptying it: then EVERY file in it, at any depth, is saved first and removed or replaced, and
`care_undo` puts each back exactly (empty sub-folders stay as empty folders; a link or special entry makes the plan refuse). `dry_run` (CLI `--plan-only`) writes nothing and downloads nothing: `outcome: "planned"`, or `"needs_approval"` (the exit code is 1) with the plan as it would
run with approval. No `confirm` is needed: the call is the intent (MCP needs `--allow-write`). `{ card, outcome: placed|planned|needs_approval|nothing_to_do, dry_run, version, plan_line (said before anything is written), folder (FolderFacts of the folder before), emptied_existing,
approval (the three parts, needs_approval only), reason (nothing_to_do only), plan (CarePlan), applied (CareApplyView, placed only), undo_id (for care_undo), summary, next }`. Progress: `operation: "firmware_place"` `stage: "plan"` carries the plan line, then the `care_build` and `care_apply` events. The older
route `care_plan` with `only: ["system_software"]` follows the same rule (`replace_firmware_folder: true` is the approval); a folder that holds anything makes the plan leave the firmware out as `firmware_folder_not_empty`.

**The emuMMC of a card, either layout** (read-only facts in `care_status`; the same JSON on every face). `facts.emummc` is `{ kind, enabled, files, problem, nintendo_present, can }`: `kind` is `partition` (on its own type-0xE0 partition: "on its own partition"), `files` (stored as files on the card: `emuMMC/<name>/eMMC/BOOT0`, `BOOT1` and the numbered parts), `config_only` (an `emummc.ini` and nothing it points at) or `null`; `files` is `{ parts, segment_bytes, storage_bytes }` for a file-based emuMMC whose parts add up (the segment is the length of part `00`); `problem` is why an emuMMC that is there cannot be used (`gap`, `wrong_size`, `part_size`, `part_names`, `boot_missing`, `boot_size`, `no_parts`, `not_regular`, `no_ini`, `no_sector`, `folder_missing`, `partition_missing`, `both_markers`, `unreadable`) or `null`; `nintendo_present` says whether the Nintendo folder the emuMMC is paired with (`nintendo_path`) exists; `can` lists what the app can do with it (`list_games`, `install_games`, `update_system`, `restore_image`; empty when it cannot be used). The layout is read from `emuMMC/emummc.ini` and the `file_based` / `raw_based` marker in the folder it names, never from a folder name. A card with a file-based emuMMC and no partition has `role: "switch_card"` in `cards`. `installed_note` is `no_emummc` for a card with no emuMMC of either kind and `unreadable` for one that cannot be used.

*Errors for a card's emuMMC* (three parts each; the front end maps both to their own kind, never to "the card was unplugged"): `not_found` with `The card labelled "X" has no emuMMC (no emuMMC partition and no emuMMC files)` (kind `no_emummc`), and `refused` with `The card labelled "X" has an emuMMC that cannot be used: <the exact reason>` (kind `emummc_unusable`, the hint depends on the reason). A card that is not attached stays `not_found` with `No attached USB card has a partition labelled "X"` (`card_removed`).

*Writing a file-based emuMMC.* A delta built for one carries `target.source: "split_files"` and `target.layout: { kind: "split_files", segment, file_sizes[] }` (the length of every file in order: BOOT0, BOOT1, 00, 01, ...; both are absent for partitions and images, so those deltas and their ids are unchanged); `delta_verify` also compares the layout. `apply_delta`, `delta-apply` and `delta-undo` apply it through the card's normal mount with no administrator rights (`core/filebased.rs`; a partition-based card still goes through the helper). Two more gate codes join the list (`GateCode`, also in the error's code): `not_mounted` (the memory-card partition must be mounted to reach the files) and `layout_mismatch` (the emuMMC files are not the set the delta was built for). `delta-apply --test-image PATH` accepts a part file or the folder of a COPY of a file-based emuMMC. One more gate code, `helper_outdated`, is a refusal before anything is asked of the installed passwordless helper: its card helper protocol is older than the program needs, it lacks an entry point, or it cannot say (see `cmd_games_helper_status`); it maps to the error code `helper_missing` with the one command `sudo switch-sd-mgr helper-install` as the hint, and nothing is written.

**`EmummcFirmwareView`** (`emummc_firmware`, MCP only with `--allow-write`, CLI `games emummc-firmware --card card:LABEL|IMAGE_COPY [--plan-only] [--offline] [--confirm <version>] [--keys FILE] [--base-offset N] [--firmware-dir DIR]`, Tauri `cmd_emummc_firmware`
with `request: { card, keys?, base_offset?, firmware_dir?, dry_run?, offline?, confirm }`): installs the firmware INTO THE CARD'S emuMMC, offline, through the delta writer (`core/emmcfw.rs`). The system update is fetched and proven as above (or `firmware_dir`); the proven install writes of `firmware-install`
(`fwinstall::apply_on`) run on a copy-on-write overlay over the card (opened read-only), the changed pages (system files, the content database save, package1 in BOOT0/BOOT1, package2 in the four BCPKG2 partitions) are exported as a delta file under `~/switch-sd-backups/deltas/`, and the one card writer applies it
(label and identity checks, the old bytes of every range, an undo file written first, read-back). The boot image packages this emuMMC uses are DISCOVERED (the package2 in its normal and safe boot partitions must equal the `nx/package2` of exactly one registered boot image package; none or several is refused as
`boot_unproven`), never asked. Refuses a downgrade, an emuMMC that already runs the version, the main card, and an unreadable emuMMC, all in three parts. `dry_run` (`--plan-only`) fetches and checks the update on this computer and writes nothing to the card. A real run needs `confirm` = the target version.
`{ card, outcome: applied|planned, dry_run, installed, target, boot_normal, boot_safe, boot_notes, plan (PlanReport of firmware-install), plan_line, warning, delta, ranges, bytes, undo_file, undo_confirm (the confirm for `apply_delta` on the undo file), verified: { ranges_hold_new_bytes, ranges, installed, version_ok,
boot_packages_ok, ok }, summary, next }`. `card` may be the path of a COPY of an emuMMC image file (then the delta is applied to the file with its undo file; an original backup is read-only and is refused by the operating system), or of a COPY of a file-based emuMMC (a part file such as `eMMC/00`, or its folder; its GPP is at 8 MiB). A card whose emuMMC is kept as files is written the same way, through the card's normal mount with no administrator rights. Progress: `operation: "emummc_firmware"` with stages `plan`, `read`, `build`, `write`, `verify`, plus the `apply_delta` events.

**`EmummcRestoreView`** (`emummc_restore`, MCP only with `--allow-write`, CLI `games emummc-restore --card card:LABEL|IMAGE_COPY --image BACKUP [--plan-only] [--confirm <plan_hash>] [--confirm-name NAME] [--acknowledge-replace] [--keys FILE]`, Tauri `cmd_emummc_restore`
with `request: { card, image, keys?, dry_run?, confirm, confirm_name?, acknowledge_replace? }`): puts the card's emuMMC back from a BACKUP IMAGE (the raw copy of its emuMMC partition) through the delta writer (`core/emmcrestore.rs`); it needs no keys. The read-only plan finds the card's emuMMC: the one type-0xe0 partition from its MBR, or, for a card that keeps its emuMMC as files, the joined files (BOOT0, BOOT1 and the parts, found from `emuMMC/emummc.ini` and the `file_based` marker; a card with neither is refused as `no_emummc`, files that do not add up as `emummc_unusable`). It requires the image to be exactly that partition's size (for files, 16 MiB longer than the joined files: the image begins with 16 MiB the console never reads, so it is read 16 MiB in), then streams the card's partition and the image side by side (4 MiB chunks, two reader threads, bounded memory), hashes the whole image on the way and merges the differing 4 KiB pages into ranges (identical stretches of up to 64 KiB between two differing pages are written with them, no range is longer than 64 MiB). A `.sha256` file
next to the image is checked (`checksum.status`: `match`, `mismatch`, `unreadable`, `absent`; a mismatch or an unreadable file refuses). The ranges become a delta file under `~/switch-sd-backups/deltas/` (the image's bytes, the card's old hashes) that the one card writer applies (label and identity checks, the old bytes of every range, an undo file with the card's current bytes of every range written first, read-back); afterwards every range is read back
from the card and compared with the image (`verified`). `dry_run` (`--plan-only`) writes nothing. A real run needs `confirm` = the plan's `plan_hash` (a digest of the card's identity, the window, the image's SHA-256 and every range with its hashes; the plan is made again and must give the same hash). A card that already holds the image is `nothing_to_do` (success, exit 0, no confirm needed). Refuses the main card (also for a plan), a size
mismatch, a bad checksum, the backup as its own target and, for an image-file copy, an image whose first 4 KiB differ (the start of a file is its identity for the writer, so the undo would be refused). When keys are found `card_version` and `image_version` name the firmware of both (best effort, never required, never printed).
`{ card, image, outcome: applied|planned|nothing_to_do, dry_run, window: [start, end], image_bytes, image_sha256, checksum: { status, file, recorded, actual }, bytes_compared, compared_seconds, ranges_to_write, bytes_to_write, card_version, image_version, versions_note, plan_hash, plan_line, warning, delta, ranges, bytes, undo_file, undo_confirm,
undo_command (`delta-undo FILE --card LABEL --yes`, or `delta-apply FILE --test-image COPY --yes` for an image copy), verified: { ranges_checked, bytes_checked, ok, first_difference }, summary, next }`. Progress: `operation: "emummc_restore"` with stages `plan`, `read`, `compare` (`done` and `total` in bytes, one event per 512 MiB), `build` (bytes, one event per 128 MiB), `restore_write`, `restore_verify` (bytes), plus the `apply_delta` events (generic `verify` and `write`). The engine looks for a stop (`cancel`) while it compares and while it builds, never once the writer has started; the compare runs twice for a real write (the plan, then again before writing, so the confirmation binds to what is on the card).


**`CareBuildView`** (`care_build`): `{ plan_hash, stage_id (= plan_hash), card, files, files_replaced, files_created, files_removed, themes_switched_off, bytes_new, bytes_needed, items: [{ id, name, files_new,
files_replaced, files_same, files_kept, files_removed, bytes, download_reused, notes }], ops: [{ action: create|replace|remove|switch_off, path, item, bytes }], downloads_reused }`. It re-reads the card and refuses
(`confirmation_required`) when the card changed since the plan. Every download is proven first (the size the host reported; the SHA-256 the host published, or the store's MD5; the whole zip read to its end);
the unpack uses the safe archive code (no `..`, no absolute or drive paths, no links, never console data); a settings file the release also ships is merged with the person's values; the person's own settings
(`bootloader/hekate_ipl.ini`, `bootloader/ini/`, `bootloader/res/`, `atmosphere/hosts/`) and a background module the person switched off are kept; files the install record proves old (still byte-for-byte what was
installed, not shared, not settings) and an older Hekate payload (by its own version block) go in as removals. Progress on `games://progress`: `operation: "care_build"`, stages `download` (`done`/`total` bytes),
`unpack`, `check` (one `discovered` item per finished item), `found: { items, files }`. A stop (`cancel`) is honoured between items.

**`CareApplyView`** (`care_apply`): `{ plan_hash, card, undo_id, run, resumed, files_written, files_removed, themes_switched_off, bytes_written, verify: CareVerifyView, summary }`. Progress: `operation: "care_apply"`,
stages `check`, `save`, `write` (`done`/`total` operations, `message` names the item in plain words, never a path), `finish`, `verify`. Errors: `refused` (`no_space`, `different_card`, `unfinished_run`, a stage that
cannot be used), `confirmation_required` (the card is not as the plan saw it: the files are named), `io` with `still_safe` "Your card was put back exactly as it was" (a handled error rolls back at once) or a hint to
finish with the same plan or undo (a half finished run), `cancelled` (a stop). **`CareVerifyView`**: `{ run, state, card, verify: { checked, ok, mismatches: [{ path, problem }] }, items: [{ id, name, expected, found,
state: current|ahead|behind|unknown|missing }], now_current, summary }`. **`CareUndoView`**: `{ run, card, state: undone|rolled_back, files_restored, files_removed, themes_switched_on, summary }`.
**`CareRunsView`**: `{ card, runs: [{ run, plan_hash, card, state, started_at, finished_at, files_changed, themes_switched_off, can_undo, steps }], unfinished: [{ run, plan_hash, started_at }] }`.

**`EmummcBackupsView`** (`emummc_backups`, read-only, always offered; CLI `games emummc-backups [--card card:LABEL] [--folder DIR] [--keys FILE]`, Tauri `cmd_emummc_backups`). Lists the backups repository: `{ folder, images: [{ path, file_name, bytes, modified, checksum: "file" | "absent", fits: bool | null, record: "present" | "absent" | "damaged", record_note, manifest: BackupManifest | null, verified: "verified" | "not_checked" | "damaged" | "changed", guard: identity class | null, layout: "ok" | "missing" | "size_differs" | "type_differs" | null }], card_partition_bytes, card: { label, kind, emummc_bytes, console, keys_source } | null, for_card: { state: "none" | "unchecked" | "verified", newest_id, newest_created, newest_verified_at } | null, summary }`. The images are the `*.img` files directly in `~/switch-sd-backups` (or `folder`), newest first (by the record's `created`, else the file's date); only the small record files are read, never the images. With `card`, `guard` and `layout` say whether each backup is of THAT emuMMC and `for_card` says whether the repository holds a backup of it (the same card and console, the same kind and size, not damaged; a read-back one is preferred). `verified: damaged` means a check found the image is not what was recorded, `changed` that its size is not the recorded one. `DeltaInfo` (`delta-info`, `cmd_games_undo_files`) names an emuMMC change by `purpose` (`emummc_system_software` with its `version`, or `emummc_restore`; null for any other), which the Saved copies list on the Backups screen shows in words.

**`EmummcBackupPlanView`** (`emummc_backup_plan`, read-only; CLI `games emummc-backup-plan --card card:LABEL|IMAGE_COPY [--folder DIR] [--keys FILE] [--reason manual|"before firmware update"|"before restore"]`, Tauri `cmd_emummc_backup_plan`): `{ card, kind: "partition" | "files", emummc_bytes, image_bytes, folder, free_bytes, reserve_bytes (15 GiB), enough_space, short_by_bytes, minutes_low, minutes_high, card_identity: { label, mbr_signature, fat_serial, size_bytes, partition_start, partition_bytes }, console: { fingerprint, keys_source }, firmware_version, reason, existing: ForCard, plan_hash, plan_line, summary, next }`. The card is only read (its first sectors for its identity; any Switch card, the main card included, because nothing is written to it). `enough_space` is false unless the folder's free space stays at least 15 GiB after the copy (or the free space cannot be read). A folder on a memory card is refused.

**`EmummcBackupView`** (`emummc_backup`, MCP only with `--allow-write`, CLI `games emummc-backup --card ... --confirm <plan_hash> [--folder DIR] [--keys FILE] [--reason ...]`, Tauri `cmd_emummc_backup`, request `{ card, folder?, keys?, reason?, confirm }`): makes the backup on this computer; never writes a card. Result `{ card, outcome: "backed_up", image, checksum_file, manifest_file, manifest, verified: true, copy_seconds, verify_seconds, summary, next }`. Progress: `operation: "emummc_backup"`, stages `plan`, `backup_copy` (bytes, one event per 256 MiB), `backup_verify` (bytes). A stop (`cancel`) is looked for between chunks and deletes everything that was made (`cancelled`, three parts). A copy that does not read back the same is deleted and the call fails.

**`EmummcBackupVerifyView`** and **`EmummcBackupRecordView`** (`emummc_backup_verify`, `emummc_backup_record`, MCP only with `--allow-write` because they write the record next to the image; CLI `games emummc-backup-verify --image PATH`, `games emummc-backup-record --image PATH [--keys FILE]`, Tauri `cmd_emummc_backup_verify`, `cmd_emummc_backup_record`, request `{ image, keys? }`). Verify: `{ image, outcome: "match" | "mismatch" | "unrecorded", bytes, sha256, recorded_sha256, checksum, verified_at, manifest, seconds, summary, next }`; a match sets `verified_at`, a mismatch (also a wrong length) sets `check_failed_at` and clears `verified_at`, so a damaged image is never shown as good. Record: `{ image, outcome: "recorded", manifest, matched_checksum_file, seconds, summary, next }`; it hashes the image (a `.sha256` file next to it is checked and a mismatch refuses), reads the firmware when the keys can, claims no card and no console, and refuses an image that already has a record. Progress stages `backup_verify` and `backup_record`.

**`BackupManifest`** (`<image>.manifest.json`, format 1; the field list is in `docs/FORMATS.md`, "emuMMC backups").

**The restore guard** (added 2026-12-02; in the plan as `guard` and `safety_copy`, the same JSON on every face). Before anything is compared the backup's record (`<image>.manifest.json`, see `EmummcBackup`) is read next to the image and the target card is described the same way (the disk signature and the data partition's volume serial from its first sectors, the size, the emuMMC partition, the console code from the card's keys), then:

| Class | Meaning | What happens |
| --- | --- | --- |
| `layout: missing` | the card has no emuMMC to put the backup onto | REFUSED in three parts (error code `refused`): making a partition is a separate job that can erase data and is never done here |
| `layout: size_differs` | the card's emuMMC is another size than the record's | REFUSED in three parts |
| `layout: type_differs` | partition versus files | REFUSED in three parts |
| `identity: match` | same card (disk signature, serial, size, partition all agree where both sides know them) and same console code | the plan's `plan_hash` is enough, as before |
| `identity: different_card` | same console, another card | `guard.strong_confirmation: true` |
| `identity: different_console` | the console codes differ | `strong_confirmation: true` |
| `identity: unknown` | no record, or no console code on either side (no keys, or only zeros) | `strong_confirmation: true` |

`guard: { identity, layout ("ok" in a plan), strong_confirmation, confirm_name, sentence, reason, record ("present" | "absent" | "damaged"), backup: { id, created, reason, card_label, console, firmware_version, verified_at } | null, target: { label, console, keys_source } }`; `sentence` names both consoles and both cards ("This backup came from console B855-... on card SWITCH2; you are about to replace the emuMMC on card SWITCHTEST (console 0795-...)."). With `strong_confirmation` a write needs `confirm_name` (the card's name; for an image file copy its file name) AND `acknowledge_replace`, together with `confirm`; without them it refuses with `confirmation_required` and nothing is written. The identity is decided again when the write runs (the plan is made again), and the card writer's own identity and old-bytes checks still apply, so a card swapped after the plan is refused. `safety_copy` says the app saves the old bytes of every changed place first (the undo file), exactly as before.

**The emuMMC route of the firmware in the care commands.** `care_plan` (`only: ["system_software"]`, or by default on a card with an emuMMC partition whose emuMMC is behind, when the keys are found) discovers the route from the card (`firmware.route`: `emummc` or `folder`; `system_route: "folder"` forces the Daybreak route). The `emummc` route has a step with `action: "emummc_update"` (no files in the card's firmware folder), `firmware.folder: "emuMMC"`, an empty `firmware.daybreak`, and a warning `emummc_update_order`; a card whose Atmosphere and Hekate cannot start the new software gets a refusal `update_startup_first` instead of a warning. `care_build` additionally reads the card's emuMMC (read-only), unpacks the proven update on this computer and prepares the delta (`CareBuildView.emummc: { installed, target, boot_normal, boot_safe, plan_line, warning, delta, ranges, bytes }`); anything that cannot be proven is refused in three parts before anything is applied. `care_apply` applies the card's files first and then the delta through the card writer (`CareApplyView.emummc: { target, delta, undo_file, undo_confirm, verified, summary }`); The plan lists the emuMMC step LAST (after every file of the card; the apply order). The run records what it did to the emuMMC beside its own record (`<backups>/<run>/emummc.json`, written BEFORE the card writer starts: `writing`, then `applied`, `not_changed` or `undone`) and `care_runs` carries it (`system_software`, `system_software_target`). `care_undo` puts a run back in the right ORDER: the emuMMC first (the saved original bytes through the one card writer), then the card's files (`system_software_put_back: true`); if the emuMMC cannot be put back (the console used the card since, or the saved bytes are gone) nothing is changed and the error is three-part, because old files with the new firmware is the one state an undo must never create; if the files then cannot be put back the emuMMC stays back on its older version (which still starts). A stop in the emuMMC step BEFORE the writer starts leaves the files updated (undo with the run id) and the emuMMC as it was, and the error begins "The card's files were updated" (an `ErrorKind` of its own in the app: planning again offers the firmware alone, the same plan is never repeated); a stop AFTER the writer started (the read-back failed) says so, says "do not start this emuMMC yet" and Undo puts it back exactly. The apply's progress stages are `apply_check` (the writer's first look at the card), `save`, `write`, `finish`, and for the undo `restore`; a Stop that arrives while the emuMMC is read is honoured at the end of `care_build` (`cancelled`, nothing applied). The emuMMC steps' progress stages are `emummc_read` and `emummc_prepare` (the build, read-only, no counts) and `emummc_write` and `emummc_verify` (the apply). `care_verify` leaves the emuMMC step out (its read-back is part of the apply). Without the console key file the plan says so BEFORE anything is downloaded: a refusal `keys_missing` when the firmware was named, a `left_out` note inside "make this card current" (the rest goes ahead); the path of the key file is never in any answer. The desktop app looks for `<workspace>/keys/prod.keys` in its own workspace (Settings reports the same file), the command line in its working folder.

*The journal and the undo.* See docs/FORMATS.md "The care journal and run record". A run stopped by a crash or a power cut leaves its journal on the card (`switch/switch-sd-mgr/journal/<run>.jsonl`): `care_apply`
with the same plan hash finishes it (`resumed: true`), `care_undo` with its run id puts the card back; a different plan is refused until then. Undo refuses, naming the files, when a file is neither the old nor the
new bytes. A card is only ever changed through `core/carewrite.rs`; `libget`'s own records (`switch/.get/packages/<name>/`) are **not** written: their layout is unverified (see FORMATS), so only the app's own record
`switch/switch-sd-mgr/installed.json` is.

**Unverified on real hardware:** every card write of this phase ran against temporary folders only (docs/DESIGN_SD_CARE.md section 25 holds the lab plan for `SWITCHTEST`).

### Boot menu: `boot_menu_status`, `boot_menu_plan`, `boot_menu_apply`, `boot_menu_undo` (docs/DESIGN_SD_CARE.md section 32)

Hekate's boot menu in plain words, with the normal plan, apply and undo. MCP tools of those names (`boot_menu_apply` and `boot_menu_undo` need `--allow-write`), `switch-sd-mgr games boot-menu-status|boot-menu-plan|boot-menu-apply|boot-menu-undo`,
and the Tauri commands `cmd_boot_menu_status`, `cmd_boot_menu_plan`, `cmd_boot_menu_apply`, `cmd_boot_menu_undo` (all take `request: { ... }`). A card is `card:LABEL`; the main card is refused by every writing step (and by the plan) through the one switch in `core/guard.rs`.

| Step | Command | Request | Writes |
| --- | --- | --- | --- |
| read | `boot_menu_status` | `{ card }` | nothing |
| plan | `boot_menu_plan` | `{ card, action, entry?, template?, name?, caption?, icon?, seconds?, make_default? }` (flat; CLI flags `--action`, `--entry`, `--template`, `--name`, `--caption`, `--icon`, `--seconds`, `--make-default`) | nothing on the card (the plan is saved on this computer under its hash) |
| apply | `boot_menu_apply` | `{ card, confirm: plan_hash }` | the menu file(s), through the care writer's journal; the old file goes to `~/switch-sd-backups/care/<run>/` |
| undo | `boot_menu_undo` | `{ card, confirm: undo_id }` | the menu file(s), put back byte for byte |

`action` is one of `add` (`template` `emummc`, `sysnand` or `stock`; optional `name`, `caption`, `icon`, `make_default`), `rename` (`entry`, `name`), `caption` (`entry`, `caption`; none removes it), `move_up`, `move_down`, `set_default` (`entry`),
`clear_default`, `wait` (`seconds`, 1 to 20) , `icon` (`entry`, `icon` below `bootloader/res`; none removes it) and `remove` (`entry`). `entry` is the `id` of a status entry: `<file>#<n>#<name>` (n counts entries of that name in that file).

**`boot_menu_status`** returns `{ card, is_main, writable, writable_reason, state: ready|no_hekate|no_menu_file|no_entries|unreadable, summary, explain: Note|null, facts: { emummc, emummc_usable, emummc_enabled, emummc_problem, package3, atmosphere },
files: [{ path, bytes, sha256, line_endings: crlf|lf|mixed|none, readable, entries }], entries: [Entry], default: { entry, name, position, list }|null, autoboot, autoboot_list, wait_seconds, wait_is_set, icons: [path],
templates: [{ id, name, kind, words, warning, can_be_default, keys, available, why_not }], problems: [Note] }`. An `Entry` is `{ id, file, list: main|ini_folder, position, name, caption, kind: emummc_cfw|sysnand_cfw|stock|payload|other, kind_words, explain, is_default,
icon, files: [{ role, path, exists }], problems: [Note], can_move_up, can_move_down, can_be_default, can_remove }`. `position` is the number Hekate gives the entry in its list (what `autoboot` counts, from 1; the entries of `hekate_ipl.ini` and of the `ini` folder are two lists).
A `Note` is `{ code, severity: problem|warning|note, what_happened, still_safe, what_to_do, entry? }`. A card with no Hekate is `state: no_hekate` with a calm `explain`, never an error. Problems named by code: `emummc_missing`, `emummc_disabled`, `package3_missing`, `payload_missing`, `icon_missing`, `kip_missing`,
`stock_fuses`, `stock_needs_disable`, `stock_default`, `default_missing`, `menu_hidden`, `name_twice`, `file_unreadable`.

**`boot_menu_plan`** returns `{ card, plan_hash, executable, undo, sentence, changes: [{ kind, text }], files: [{ path, old, new, lines: { kept, removed, added } }], entries_after: [{ position, name, kind_words, is_default }], warnings: [Note], refusals: [Note], nothing_to_do, kept }`.
`plan_hash` is empty unless `executable`. Refusals (three parts, nothing changed): `no_hekate`, `no_emummc` (an emuMMC entry on a card with no usable emuMMC), `no_package3` (an emuMMC or SysNAND entry on a card with no `atmosphere/package3`), `stock_not_default`, `last_entry`, `bad_wait` (0 would hide the menu; over 20 is longer than Hekate honours),
`name_taken`, `name_empty`, `name_long`, `name_chars`, `bad_template`, `icon_missing`, `entry_not_ready` (the entry cannot start: it cannot be the default), `already_first`, `already_last`, `no_such_entry`, `file_unreadable`, and the main card or a card that is not a Switch card (`refused`).
**`boot_menu_apply`** plans again and compares: a card that changed since the plan (a file edited, the emuMMC gone) is refused (`confirmation_required`) and nothing is written; otherwise the files go through the care writer (journal on the card, the old file saved and hash-checked first, a temporary name then a rename, undo record) and are read back:
`{ plan_hash, card, undo_id, run, resumed, files_written, bytes_written, verified: { ok, files: [{ path, expected_sha256, found_sha256, same }], lines_kept, lines_changed, unknown_content_preserved }, status, summary }`. A run stopped by a crash is finished by running it again with the same plan; `care_undo` or `boot_menu_undo` puts the card back.
**`boot_menu_undo`** refuses a run that was not a boot menu change and returns `{ run, card, state, files_restored, files_removed, themes_switched_on, summary, status }`.
`icon_get` also takes `kind: boot` (`path` a `.bmp` below `bootloader/res`, at most 512 KiB; the data URL is `image/bmp`).

### Your own files: `own_files_status`, `own_files_plan`, `own_files_apply`, `own_files_undo`, `own_files_save_plan`, `own_files_save` (docs/DESIGN_SD_CARE.md section 43)

The folder of your own files (themes, scripts, boot pictures, a payload, an app's own marker file) set against a card, with the normal plan, apply and undo, and the way back (keep what is on the card in the folder).
MCP tools of those names (`own_files_apply`, `own_files_undo` and `own_files_save` need `--allow-write`), `switch-sd-mgr games own-files-status|own-files-plan|own-files-apply|own-files-undo|own-files-save-plan|own-files-save`,
and the Tauri commands `cmd_own_files_status`, `cmd_own_files_plan`, `cmd_own_files_apply`, `cmd_own_files_undo`, `cmd_own_files_save_plan`, `cmd_own_files_save` (all take `request: { ... }`). A card is `card:LABEL`.
The folder is the one in Settings (`custom_stuff_root`) unless a request names another with `folder`. The main card is changed only by the owner's own action in the app, through the one switch in `core/guard.rs`; agents and tests use the test card.

| Step | Command | Request | Writes |
| --- | --- | --- | --- |
| read | `own_files_status` | `{ card, folder? }` | nothing |
| plan | `own_files_plan` | `{ card, folder?, replace_different? }` (CLI `--replace-different`) | nothing on the card (the plan is saved on this computer under its hash) |
| apply | `own_files_apply` | `{ card, confirm: plan_hash }` | the planned files, through the care writer's journal; a file it replaces is saved first |
| undo | `own_files_undo` | `{ card, confirm: undo_id }` | every file back as it was, byte for byte; refuses a run that was not an own files change |
| read | `own_files_save_plan` | `{ card, folder? }` | nothing |
| save | `own_files_save` | `{ card, folder?, confirm: plan_hash }` | only your folder: files from the card that are not in it yet; never replaces a file of the folder, never changes the card |

**`own_files_status`** and **`own_files_plan`** return `{ card, is_main, writable, writable_reason, folder, folder_exists, plan_hash, executable, replace_different, sentence, undo, counts: { total, same, missing, different, left_out, will_put, replaces, kept }, groups: [{ kind, total, same, missing, different }], files: [{ path, rel, kind, size, state: same|missing|different, will_put }], left_out: [{ path, code, what_happened, still_safe, what_to_do }], bytes_new }`.
`kind` is `theme`, `script`, `boot_picture`, `payload`, `app` or `other`, decided from the file's content (never its name alone). `path` is where it goes on the card (the folder's spelling is matched to the card's without regard to case: `Themes/` is `themes/`); `rel` is its place in the folder.
By default only what is missing is put; a file the card has with other bytes is shown (`different`) and kept, unless `replace_different` is set, and then it is saved first. `plan_hash` is empty unless `executable`. A file that is not placed is listed in `left_out` in three parts (a link, a file whose content is not what its name says, the boot menu's own file, keys, anything outside the allowed places).
**`own_files_apply`** plans again and compares: a folder or card that changed since the plan is refused (`confirmation_required`) and nothing is written; otherwise each file is copied from the folder, hashed again, and written through the care writer (journal on the card, old bytes saved and checked first, a temporary name then a rename, undo record) and read back:
`{ plan_hash, card, undo_id, run, resumed, files_written, bytes_written, verified: { ok, checked, files: [{ path, expected_sha256, found_sha256, same }] }, summary }`. A run stopped by a crash is finished by running it again with the same plan; `care_undo` or `own_files_undo` puts the card back.
**`own_files_undo`** returns `{ run, card, state, files_restored, files_removed, themes_switched_on, summary }`. **`own_files_save_plan`** and **`own_files_save`** return `{ card, folder, plan_hash, executable, sentence, new, same, different, files: [{ path, rel, kind, size, state }], added }`.

## MCP tools (same functions, JSON in and out)

Read-only (always): `cards`, `care_cards`, `care_status`, `care_plan`, `care_runs`, `care_verify`, `emummc_backups`, `emummc_backup_plan`, `boot_menu_status`, `boot_menu_plan`, `own_files_status`, `own_files_plan`, `own_files_save_plan`, `firmware_latest`, `icon_get`, `catalog_list`, `library_folders`, `library_folder_contents`, `library_folder_open`, `library_list`, `library_game`, `library_select`, `helper_status`, `keys_status`, `setup_status`, `title_names`, `installed_titles` (`metadata: false` skips names
and icons), `title_detail`, `install_plan`, `uninstall_plan`, `uninstall_bulk_plan`, `move_plan`,
`move_repair_plan`, `library_config`, `library_scan`, `library_plan` (takes `pin`), `package_inspect`, `delta_info`,
`delta_verify`, `sd_ls`, `card_health`, `games_check`, `fix_plan`, `clone_plan`, `firmware_status`, `firmware_plan`, `undo_files`, `queue_list`,
`app_update_check`. With `--allow-write`: `care_build`, `firmware_fetch` and `emummc_backup` (write this computer only; `emummc_backup` only reads the card), `emummc_backup_verify` and `emummc_backup_record` (write only the record next to a backup image), `care_apply`, `care_undo`, `care_leave_alone`, `boot_menu_apply`, `boot_menu_undo` (the card's files), `own_files_apply`, `own_files_undo` (the card's files), `own_files_save` (only your folder), `install_build`, `uninstall_build`, `uninstall_bulk_build`, `uninstall_finish`,
`fix_build`, `move_build`, `move_repair_build`, `move_finish`, `apply_delta` (also used to undo), `export_nsp`, and the
tools that change only the app's own files: `library_set_config`, `library_folder_rename`, `setup_keys_folder`, `queue_add_install`, `queue_add_uninstall`,
`queue_add_move`, `queue_clear`, `queue_run` (with `apply` it writes the card and needs `confirmed: true`), plus
`app_update_apply` (replaces the program file, see "Updating the program"). Every tool that changes something starts its
description with `WRITES`, is hidden without `--allow-write`, and (except the app-file ones above) needs `confirm`
(the plan hash, the delta id, the title id or the version, as in the commands above); paths (`export_dir` too) must
be inside `--allow-root` folders. Arguments are snake_case (`title_id`, `delta_out`, `export_first`); the bulk tools take
`items: [{ title_id, cascade }]`; arguments with a fixed set of values (`to`, `storage`, `hardware`, `choice`) are
enums in the schema and anything else is refused. Results are `{ content: [text], structuredContent: <the JSON above>, isError }`.
A tool error is a result with `isError: true` and `structuredContent.error = { code, message, hint, still_safe,
what_to_do }` (the three plain parts); only an unknown tool, an unknown method or a malformed message is a protocol error.
The `cards` tool wraps the list as `{ cards: [...] }`; everything else returns the JSON of the matching Tauri command.

## Command line (`games`, `self-update`)

`switch-sd-mgr games <command>` has one command per MCP tool, **generated from the tool list**
(`core/mcp.rs`, `gamescli.rs`): the command is the tool name with dashes (`uninstall-bulk-plan`), every flag is the
argument name with dashes (`--export-first`, `--export-dir`, `--sd-root`), required flags are required, and the JSON on
standard output is the tool's `structuredContent`. Because it is generated, a tool cannot exist in MCP and not on the
command line. Details a script needs:

* Every command that takes a card has `--image card:LABEL|FILE` (required), `--keys`, `--base-offset`, `--sd-root`.
  Bulk removal takes `--title ID` (repeat) and `--no-cascade`, or `--items '<json>'`.
* The result is JSON on standard output; progress and a one-line summary go to standard error. With the global `--json`
  the summary is dropped and errors are JSON too: `{ "error": { code, message, hint, still_safe, what_to_do } }` on
  standard output. Without it an error is three lines on standard error: What happened, What is still safe, What to do.
* Exit codes: **0** done; **1** a problem was found or it could not be done (an error, or a plan that is not
  executable / not installable, `card-health` or `games check` with `overall = "problem"`, a `delta-verify` that does not fit, a library
  scan with failures: the JSON is still printed); **2** wrong arguments (usage error, unknown value, missing flag).
* The path rules of the MCP server do not apply (the person typing owns the files); every safety gate of `core::api`
  does: the main card is refused by every write, builds need `--confirm` from the plan, applying needs the delta id.
* `switch-sd-mgr games --help` lists the commands, `games <command> --help` gives the description, an example and
  the exit codes.

`switch-sd-mgr self-update [--check] [--yes]` is described under "Updating the program". The older flat commands
(`install`, `uninstall`, `move`, `move-repair`, `card-health`, `library-plan`, `nsp-export`, ...) remain the research and
rehearsal toolbox with their own output; `move-repair --choice <name>` takes the same four plain names (and still the hidden
`--direction forward|back`).

## First-run setup

The setup (`SetupModal`) is a live walk over commands that already existed plus the read-only `cmd_setup_status`: the card in use and the
data and custom folders are saved at once with `cmd_set_paths`; the sources step calls `cmd_restore_default_sources` (the starter set) or
`cmd_import_sources_file`; finishing calls `cmd_set_ui_settings { walkthrough_completed: true }`. The setup report is computed by `core/setup.rs`,
and where the app keeps its files by `core/userdata.rs`: beside the program in a portable package (a `configs/` folder or a settings file next to
the program), otherwise in the per-user folder (`$XDG_DATA_HOME` or `~/.local/share`, `~/Library/Application Support`, `%APPDATA%`, each with
`switch-sd-mgr/`), so a development run and an installed app never need to write next to the program. The reviewed public configs are compiled in:
a missing data folder is seeded from them (never overwriting a file), and `cmd_restore_default_sources` falls back to the compiled-in starter list
when `<data>/sources.defaults.json` is not there. `cmd_restore_default_sources` and `cmd_import_sources_file` reject with an `ApiError`
(`{ code, message, hint }`): `invalid_argument` or `not_found` for a file that is not a sources list (the front end's `sources_invalid`), `busy`, and `io`
for everything the disk refuses (`sources_failed`); `src/api/errors.ts` (`mapSourcesError`, `mapSetupError`) turns them into the three-part messages. A missing
`sources.json` reads as an empty list.

## Lab tools (developer tools, command line only)

The hardware-lab tools are command-line commands over `core::api` and the lab modules (`labfiles`, `labfake`, `labengine`, `labfixture`,
`labrun`); they have no MCP tool and no app command, on purpose: they are for the people who test the product, not for its users, and they
write only test cards or generated folders. The parity matrix below therefore does not list them. Writes go through
`api::lab_open` (the one gate, `open_writable`, which asks `guard`), `api::lab_apply` and `api::lab_undo`; `api::LabCard` is a test card by label
or a generated lab card in a folder (only a folder with the marker `labfake` writes). Also in `api`: `lab_read_root` (the folder a lab reads;
the main card is refused), `lab_data_dir`, `lab_reports_dir` and `lab_journal_dir`.

| Command | Reads / writes | Result |
| --- | --- | --- |
| `lab-files-capture --card card:LABEL\|--dir FOLDER --out FILE [--include-nintendo]` | reads the card; writes one new file | manifest `{version, excluded, files[{path,size,sha256}], dirs[], skipped[], files_total, bytes_total}`; a key file has `sha256: null` and is never read |
| `lab-files-diff BEFORE AFTER [--json]` | reads two files | `{identical, added[], removed[], changed[{path,before,after}], dirs_added[], dirs_removed[]}`; exit 1 when different |
| `lab-fake-card --out FOLDER [--behind]` | writes a new generated folder | the card's label `LABFAKE` and its fake app `labpad` |
| `lab-fixture-older / -modified --card\|--dir --item ID [--yes]`, `lab-fixture-clean --card\|--dir [--yes]` | a care run on a test card (a real card needs `--yes`) | `{kind, run, item, path, detail, recorded_version}`; clean: `{had_journal, undone[], equals_baseline, difference}` |
| `lab-run SCENARIO\|all --dir FOLDER [--fake-sources] \| --target card:LABEL --real --yes --item ID [--report FILE]` | a generated card, or a test card | `{passed, mode, reports[{scenario, steps[{n,name,passed,detail}], ...}]}`; exit 0 all passed, 1 a step failed |

## Parity matrix

Every capability exists as an MCP tool, a `games` command and a Tauri command, with the same JSON (a test,
`every_capability_exists_on_all_three_faces`, fails when one is missing; another walks the tool list and the command
tree). `games <command>` is the tool name with dashes.

| Capability (MCP tool = `games` command) | Tauri command | Writes |
| --- | --- | --- |
| `cards`, `helper_status`, `keys_status`, `setup_status` | `cmd_games_cards`, `cmd_games_helper_status`, `cmd_keys_status`, `cmd_setup_status` | no |
| `care_cards`, `care_status`, `firmware_latest` | `cmd_care_cards`, `cmd_care_status`, `cmd_firmware_latest` | no (reads the card's files; with `refresh` the network; writes only the app's own online cache) |
| `care_plan`, `care_runs`, `care_verify` | `cmd_care_plan`, `cmd_care_runs`, `cmd_care_verify` | no (`care_plan` saves its plan on this computer; with `refresh` the network) |
| `care_leave_alone` | `cmd_care_leave_alone` | the card's install record (one small journaled file; never the main card; `care_undo` puts it back) |
| `boot_menu_status`, `boot_menu_plan` | `cmd_boot_menu_status`, `cmd_boot_menu_plan` | no (`boot_menu_plan` keeps its plan on this computer under its hash) |
| `boot_menu_apply`, `boot_menu_undo` | `cmd_boot_menu_apply`, `cmd_boot_menu_undo` | the card's boot menu file(s) (a plain mounted folder, journaled by the care writer; never the main card) |
| `own_files_status`, `own_files_plan`, `own_files_save_plan` | `cmd_own_files_status`, `cmd_own_files_plan`, `cmd_own_files_save_plan` | nothing on the card (a plan is saved on this computer under its hash) |
| `own_files_apply`, `own_files_undo` | `cmd_own_files_apply`, `cmd_own_files_undo` | the files of your own folder on the card (a plain mounted folder, journaled by the care writer) |
| `own_files_save` | `cmd_own_files_save` | only your own folder on this computer |
| `care_build`, `firmware_fetch` | `cmd_care_build`, `cmd_firmware_fetch` | this computer only (downloads and staged files; never the card) |
| `firmware_place` | `cmd_firmware_place` | the card's files (a plain mounted folder, journaled; never the main card): the one-command Daybreak route |
| `emummc_firmware` | `cmd_emummc_firmware` | the card's emuMMC (raw partition) through the delta writer, with an undo file saved first; never the main card |
| `emummc_restore` | `cmd_emummc_restore` | the card's emuMMC (raw partition) through the delta writer: only the areas that differ from the backup image, an undo file saved first; never the main card |
| `emummc_backups`, `emummc_backup_plan` | `cmd_emummc_backups`, `cmd_emummc_backup_plan` | no (lists `*.img` files, their `.sha256` and `.manifest.json` neighbours; the plan reads a card's first sectors) |
| `emummc_backup` | `cmd_emummc_backup` | this computer only (`~/switch-sd-backups`: the image, its `.sha256` and its record; the card is only read; a stop deletes what was made) |
| `emummc_backup_verify`, `emummc_backup_record` | `cmd_emummc_backup_verify`, `cmd_emummc_backup_record` | the record next to a backup image (and the `.sha256` file when it is missing); never a card |
| `care_apply`, `care_undo` | `cmd_care_apply`, `cmd_care_undo` | the card's files (a plain mounted folder, journaled; never the main card) |
| `icon_get`, `catalog_list` | `cmd_icon_get`, `cmd_catalog_list` | no (an icon is read from a card file or downloaded once with `network`, cached; the catalogue only with `refresh`; nothing written to a card) |
| `setup_keys_folder` | `cmd_setup_keys_folder` | an empty owner-only `keys` folder in the workspace |
| `installed_titles`, `title_names`, `title_detail`, `package_inspect`, `sd_ls` | `cmd_games_installed`, `cmd_games_title_names`, `cmd_games_title_detail`, `cmd_games_package_inspect`, `cmd_games_sd_ls` | no (`title_names` with `refresh` reads one public file from the network) |
| `storage_status`, `storage_plan`, `storage_free`, `storage_settings` | `cmd_storage_status`, `cmd_storage_plan`, `cmd_storage_free`, `cmd_storage_settings` | no card, no key: only the app's own cache and saved-copy folders (`storage_free`, `storage_settings` write there) |
| `names_db_status`, `names_db_update`, `names_db_pictures`, `emummc_games` | `cmd_names_db_status`, `cmd_names_db_update`, `cmd_names_db_pictures`, `cmd_games_emummc_games` | no card (`names_db_update` and `names_db_pictures` use the network and keep files in the app's own cache only) |
| `names_db_settings` | `cmd_names_db_settings` | the app's own settings file only |
| `library_config`, `library_scan`, `library_plan` | `cmd_games_library_config`, `cmd_games_library_scan`, `cmd_games_library_plan` | no (scan writes the index cache and the icon cache) |
| `library_folders`, `library_list`, `library_game`, `library_select` | `cmd_games_library_folders`, `cmd_games_library_list`, `cmd_games_library_game`, `cmd_games_library_select` | no (read the saved index; a named card is read, never written) |
| `library_folder_contents` | `cmd_games_library_folder_contents` | no (reads the saved index only) |
| `library_folder_open` | `cmd_games_library_folder_open` | no (starts the computer's file manager on a registered folder; no file is changed) |
| `library_folder_rename` | `cmd_games_library_folder_rename` | the library settings file and the saved index (the app's own files) |
| `library_set_config` | `cmd_games_library_set_config` | the library settings file |
| `install_plan` / `install_build` | `cmd_games_install_plan` / `cmd_games_install_build` | build: delta (and SD files) |
| `uninstall_plan`, `uninstall_bulk_plan` / `uninstall_build`, `uninstall_bulk_build` / `uninstall_finish` | `cmd_games_uninstall_plan`, `cmd_games_uninstall_bulk_plan` / `cmd_games_uninstall_build`, `cmd_games_uninstall_bulk_build` / `cmd_games_uninstall_finish` | build: delta (+ exports); finish: card files |
| `move_plan` / `move_build` / `move_finish` | `cmd_games_move_plan` / `cmd_games_move_build` / `cmd_games_move_finish` | build: delta + card files; finish: card files |
| `move_repair_plan` / `move_repair_build` (then `move_finish`) | `cmd_games_move_repair_plan` / `cmd_games_move_repair_build` | build: delta + card files |
| `card_health`, `fix_plan` / `fix_build` | `cmd_games_card_health`, `cmd_games_fix_plan` / `cmd_games_fix_build` | build: delta |
| `games_check` | `cmd_games_check` | no (reads every game file, writes nothing) |
| `clone_plan` | `cmd_games_clone_plan` | no (reads the source card, writes nothing) |
| `firmware_status`, `firmware_plan` | `cmd_games_firmware_status`, `cmd_games_firmware_plan` | no |
| `delta_info`, `delta_verify`, `undo_files` | `cmd_games_delta_info`, `cmd_games_delta_verify`, `cmd_games_undo_files` | no |
| `apply_delta` (also undoes) | `cmd_games_delta_apply`, `cmd_games_undo` | the card (helper) |
| `export_nsp` | `cmd_games_export_nsp` | NSP files in a new folder |
| `queue_list` | `cmd_queue_list` | no |
| `queue_add_install`, `queue_add_uninstall`, `queue_add_move`, `queue_clear`, `queue_run` | `cmd_queue_add_install`, `cmd_queue_add_uninstall`, `cmd_queue_add_move`, `cmd_queue_clear`, `cmd_queue_run` | queue file; `queue_run --apply` the card |
| `app_update_check` / `app_update_apply` | `cmd_app_update_check` / `cmd_app_update_apply` | apply: the program file |

`clone-plan` is also a top-level command (an alias of `games clone-plan`: same flags, same JSON).

Only one face has: `cmd_games_icon` (artwork as a data URL for a screen), `cmd_games_operation` and `cmd_games_cancel`
(stopping a running call: an MCP client cancels the request, the command line is stopped with Ctrl-C), and the older flat
command line research tools (`repair-content-folders`, `nand-*`, `save-*`, `lab-*`, the Rust `delta-apply` / `delta-undo`
card writer and so on).

## Updating the program

The program updates itself from the GitHub releases of `ImYourBoyRoy/switch-sd-mgr` (`core/selfupdate.rs`, one
implementation for all three faces). **A check only reads release information; nothing is downloaded or installed
without an explicit install step, and the app never runs what it downloaded.** Release assets and their names
(`selfupdate::assets`, produced by `.github/workflows/release.yml`):

| Asset | Content |
| --- | --- |
| `Switch-SD-Manager_Windows_Portable.zip`, `Switch-SD-Manager_macOS_Portable.tar.gz`, `Switch-SD-Manager_Linux_Portable.tar.gz` | the portable bundles (program file `Switch_SD_Manager[.exe]` plus the seed folders) |
| `<archive>.sha256` | `<sha256>  <archive name>` |
| `SHA256SUMS` | the same lines for every archive and the SBOM |
| `Switch-SD-Manager.sbom.cdx.json` | CycloneDX SBOM |

The release also carries a build-provenance attestation (`gh attestation verify <file> --repo ImYourBoyRoy/switch-sd-mgr`).
Install steps: look up the latest release over the app's approved-host HTTPS code, compare versions (semver), pick the
archive for this system, read `SHA256SUMS` and the asset's `.sha256` (they, and GitHub's own digest, must agree; a release
without them is refused before anything is downloaded), download, check the SHA-256, unpack **only** the program file
next to the old one, park the old program as `<name>.old-*` (put back if the swap fails; removed at the next start) and
rename the new one into place. Configs, the SD folder and every user file are never touched. A package-managed install
(a package marker at `<prefix>/share/switch-sd-mgr/install-source`, a system folder, a macOS app bundle, a Windows
Program Files install) or a folder that cannot be written is refused with what to do instead. After an update the new
version runs when the program is started again (`restart_required: true`).

| Face | Check (read-only) | Install |
| --- | --- | --- |
| Tauri | `cmd_app_update_check()` -> `UpdateInfo` | `cmd_app_update_apply({ confirm })` -> `UpdateResult`; progress event `app://update-progress` |
| MCP | `app_update_check` | `app_update_apply { confirm }` (write tool) |
| Command line | `self-update --check [--json]` | `self-update [--yes]` |
| Start-up | the app checks once a few seconds after start when `update_check` is on and emits `app://update-available` with `UpdateInfo` when `newer` | never automatic |

`UpdateInfo`: `{ current, latest, newer, notes: string|null, published_at, asset: string|null, asset_url, has_checksums,
install: { kind: "portable"|"package"|"read_only"|"unsupported_platform", can_update_itself, reason, what_to_do,
executable }, releases_url }`. `UpdateResult`: `{ updated, from, to, asset, sha256, replaced, previous_kept_as,
restart_required, verify_hint }`; `updated: false` means the program was already the newest. `confirm` must be the
`latest` version the person was shown (`confirmation_required` otherwise or when a newer release appeared meanwhile).
Errors use the usual `{ code, message, hint }`: offline is `io` ("Could not look for a new version ... Nothing was
changed"), a checksum mismatch or a missing checksum is `refused`, a package-managed install is `refused` with the
package manager hint.

**The setting.** `update_check` (boolean, default **true**) is the one setting for "check for updates automatically at
start". It is part of `cmd_get_ui_settings` / `cmd_set_ui_settings` (`UiSettings.update_check`,
`UiSettingsUpdate.update_check`) in the portable settings file. It only controls the automatic check at start; an
explicit check or install always works. There is no telemetry: the check is one request for the public release list.
The game-update screen's old "check for updates automatically" switch (`update.policy.auto`, kept in the browser's
local storage) is not read by anything: the front end should show `update_check` there and migrate the old value once.

## Limits

* The emuMMC range writer (`delta-apply` / `delta-undo`) and the journaled card-file care writer (`care-apply` / `care-undo`) are distinct Rust write paths. Linux range apply/undo and focused file-care add/replace/verify/undo were proven on `SWITCHTEST`; Windows and macOS are compiled but not run.
* A move writes the memory card's files directly while building; a delta applies the console side. Run
  `move_finish` after the delta was applied (the queue does it for a queued move). Moving back is the undo.
* The same holds for removing a game stored on the memory card: its files are deleted by
  `uninstall_finish`, after the delta was applied. Only changes built by the app (GUI, MCP, queue, `games`) are in the
  finish journal; one made with the older flat `uninstall` command is not, so its undo file is not recognised as unsafe once
  finished (the flat command refuses to remove an SD game together with `--delta-out` for that reason).
* Export first needs free space in the export folder (the plan says how much) and refuses to overwrite.
* Firmware install is not offered for a card.
* Library scans read headers only; `library_plan` needs a scan first. Compressed packages (NSZ, XCZ) are planned like
  plain ones.
* Cancelling stops at stage boundaries, not in the middle of one file copy.
* Only on the older flat command line: `repair-content-folders`, the Rust `delta-apply` / `delta-undo` card writer, and all
  read-only research commands.
* Status of the claims above: install, move, `move-repair` (proven with the former `forward` / `back` words), export-first
  removal and the memory-card removal finish were proven on a real console with a test card (2026-11-27). The Rust range writer
  applied an install and an uninstall delta on `SWITCHTEST` (2026-11-28); undo of the uninstall matched the card byte-for-byte,
  and undo of the older install was refused after the console changed bytes. The care writer's real-FAT add/replace/verify/undo
  and changed-byte refusal were proven on `SWITCHTEST` (2026-11-29). Windows and macOS remain compiled only.
  The `games` commands, the work queue tools and the self-update are new and covered by tests, not yet by a hardware lab or a
  real release.

### Where a card's games live and what the app may do with them (docs/DESIGN_SD_CARE.md section 36)

One truth per card, in the card facts on every face: `care_cards` and `care_status` (`cmd_care_cards`, `cmd_care_status`, MCP `care_cards`/`care_status`, `games care-cards`/`care-status`) carry, next to `facts.emummc`:

```json
"games": { "home": "sysnand", "can_list": true, "can_change": false, "can_install": true, "emummc_usable": true,
           "emummc_nintendo_present": false, "emummc_problem": null, "sysnand_files": 394, "sysnand_bytes": 177623769088,
           "why": { "what_happened": "These games live in your console's own storage.",
                    "still_safe": "This app can show them but cannot change them, and nothing on the card was touched.",
                    "what_to_do": "Use the console's Manage Software to remove or update them. You can still add games to the emuMMC on this card." } },
"keys_source": "card_file", "console_fingerprint": "4D2B-A07E-91C3-5BF2"
```

* `home`: `emummc`, `sysnand` (the console installed them into the card's own `Nintendo` folder) or `unknown`. `can_change` (move, remove a game, its update or its extras, repair a move, tidy the console storage) is true only for `emummc`; `can_install` when the emuMMC is usable; `why` (three plain parts) is present only when the games cannot be changed.
* `keys_source` is where the keys this card is read with came from: `card_file` (its own `switch/prod.keys`: always preferred), `workspace` (the app's keys folder), `environment` or `home_folder`; `null` with no keys. `console_fingerprint` is a stable code of the console they belong to (the first 64 bits of a SHA-256 over device-unique key material, four groups of four hex digits, for example `4D2B-A07E-91C3-5BF2`; never the key, and not reversible); `null` with no usable key material. `keys_status` carries the same `console_fingerprint` and `newest_key_generation` (the newest master key the file holds, `0x12` = 18). Neither field ever carries a key.
* **Refusals.** On a card whose games the app cannot change, `uninstall_plan`, `uninstall_bulk_plan`/`_build`, `uninstall_build`, `move_plan`/`move_build`, `move_repair_plan`/`move_repair_build`, `fix_plan`/`fix_build` and `library_plan` return `refused` with the same three plain parts on every face (`message` = what happened, `still_safe`, `hint` = what to do). The screens never offer them. Image files and folders (rehearsals) are not refused.
* **`installed_titles` / `cmd_games_installed` on such a card** reads the games from the card's own files (`core/sysnand.rs`, with the keys file's `sd_seed`, each file proved by its NAX0 header MAC): the same shape as always, every record `storage: "sd card"`, `firmware: null`, sizes the real file sizes, plus `games` (the capability) and `sysnand: { readable, files, bytes, games, updates, extras, unreadable_files, need_newer_keys, damaged_games[], base_not_readable[], unreferenced_files, problem? }` (`problem` has the three plain parts when the seed is missing or does not open the files; the files are then only counted). A game whose name cannot be read has `meta.name_state: "not_known"` and `meta.name_reason` (plain words, pointing to the Game names database) and no name; `name_state: "known"` otherwise. The hook that will fill names from the database is `titlenames::resolve_known_game` (local caches only).
* **`card_health` / `cmd_games_card_health` on such a card** is checked from the card's own files (`core/healthfiles.rs`): passed checks, `broken_games` (a part a game's own list names is missing) and `unreadable_files` as real findings, `unchecked` for what cannot be known (the console's own list, lists that need a newer key file), no `safe_fixes`, no `suggestions`.
* The error code a front end sees is `refused`; `src/api/errors.ts` maps its words ("console's own storage") to the kind `games_not_changeable`.

