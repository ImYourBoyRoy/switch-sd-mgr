# API surface for the GUI (and agents)

One service layer, `src-tauri/src/core/api.rs`, backs three front doors: the Tauri commands in
`src-tauri/src/commands/games.rs` (this document), the `switch-sd-mgr mcp` server (`core/mcp.rs`, README
section "MCP server") and the command line. A GUI view never reads a card, parses a file or decides what is
safe: it calls a command, shows the result, and passes a confirmation token back. Everything below was written
from the code; where a type is described as "see X" the Rust struct is the exact reference.

## Conventions

**Calling.** `invoke('cmd_games_install_plan', { target, packages, options })`. Tauri turns the Rust argument
names into camelCase: `title_id` is `titleId`, `out_dir` `outDir`, `firmware_dir` `firmwareDir`, `undo_file`
`undoFile`, `undo_out` `undoOut`, `dry_run` `dryRun`. Fields **inside** the objects (`TargetSpec`, plans,
reports) are snake_case exactly as listed.

**Errors.** Every `cmd_games_*` / `cmd_queue_*` command rejects with an object, never a string:

```json
{ "code": "refused", "message": "…", "hint": "…" | null }
```

`code` is one of `invalid_argument`, `not_found`, `refused` (a safety rule or a plan refusal: nothing was
changed), `busy` (another heavy operation is running; try later), `cancelled`, `io`, `unsupported` (raw card
writing on a non-Linux platform), `helper_missing` (`hint` holds the one-time setup command),
`confirmation_required` (the token is missing or stale: plan again), `path_not_allowed`, `internal`.
Show `message` (and `hint`) to the person; branch on `code`.

**Progress.** Long commands emit the Tauri event `games://progress` with
`{ operation, stage, message, done: number|null, total: number|null }` (`done`/`total` are set by the library
scan). `cmd_games_cancel()` stops the running operation at its next stage; `cmd_games_operation()` returns the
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
The main card (label `SWITCH SD`) is refused by every write.

**Plan, build, apply.** Anything that changes a card has three steps, and a token links them:

1. *Plan* (read-only) returns `plan_hash`.
2. *Build* needs `confirm = plan_hash` (it re-plans against the card as it is now and refuses if the plan
   changed), and writes a **delta file** (never a block device). Result: `delta: { path, ranges, bytes, delta_id }`.
3. *Apply* needs `confirm = delta_id`, checks the card still matches, and writes the card through the
   root-owned passwordless helper (Linux). It returns `{ applied, undo_file, output }`.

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
| `cmd_keys_status` (commands/keys.rs) | none | `KeyStatus`: `{ found, path, source: "environment"\|"workspace"\|"sd_card"\|"home_folder", readable, private_permissions, master_keys, header_key, bis_keys, title_keks, sd_card_sources, complete_for_games }`. No key value is ever returned. |
| `cmd_games_cards` | none | `Card[]`: `{ device, size_bytes, model, role: "main_card"\|"test_card"\|"rcm_loader"\|…, total_bytes: number\|null, free_bytes: number\|null, partitions: [{ device, label, fstype, size_bytes, mounted_at[], emummc_partition, total_bytes: number\|null, free_bytes: number\|null }] }`. `total_bytes` / `free_bytes` of a card are the file system size and free space of its **mounted** partitions added up; of a partition, its own. They are `null` (never 0) when the card or partition is not mounted or the platform cannot tell. `size_bytes` is still the raw device size. |
| `cmd_games_helper_status` | none | `{ platform_supported, helper_installed, passwordless: bool\|null, helper_path, setup_command }` |
| `cmd_games_operation` / `cmd_games_cancel` | none | `string\|null` / nothing |

### Games list

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_installed` | `target` | `{ label, firmware: "23.5.0"\|null, inventory, meta, notes[] }`. `inventory = { apps[], ticket_count, warnings[], unreferenced_content_meta[] }`; each app `{ application_id, registered_at, listed_version, required_version, records[] }`; each record `{ title_id, version, kind: "application"\|"patch"\|"add-on"\|"other", storage: "built-in user"\|"sd card", in_content_db, contents[], ticket }`. `meta` maps `application_id` to `{ name, publisher, display_version, icon_path, storage: "built-in user"\|"sd card"\|"mixed", update_version, dlc_count, sizes: { base, update, dlc, other, total }, problem, warnings[] }` (all `null`/empty when the control data could not be read; `problem` says why). Reads names and icons from each game's control NCA, so it takes a while on a big card; progress is emitted. |
| `cmd_games_icon` | `path` (an `icon_path`) | `"data:image/jpeg;base64,…"`. Only files in the icon cache are served. |
| `cmd_games_title_detail` | `target, title_id` | `{ app, meta, uninstall }`: one application with its records and the uninstall plan for it. |
| `cmd_games_sd_ls` | `target, verify?: number` | `{ token_matches, nintendo, saves[], content[] }` or, with `verify`, `{ token_matches, verify }` (hashes that many content files). |
| `cmd_games_package_inspect` | `path, keys?, deep?` | `PackageReport` (see `nspfile::PackageReport`): `{ path, size_bytes, container, shape, metas[{ title_id, version, meta_type_name, required_system_version, contents[] }], tickets[], problems[], … }`. |

### Library

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_library_config` | none | `{ version, sources: [{ label, path, priority, enabled, include[], exclude[] }] }` (empty list when never configured) |
| `cmd_games_library_set_config` | `config` (same shape) | `null`; validated before it is saved |
| `cmd_games_library_scan` | `keys` (path), `request: { rescan?: bool, limit?: number }` | `ScanReport`: `{ sources: [{ label, path, enabled, readable, files_found, skipped_folders, error }], packages, inspected, reused, failed, removed, cancelled, elapsed_ms }`. Progress events carry `done`/`total`. What a package holds is read from its content meta, never from its file name. (`keys` is the one place a path is passed: use `cmd_keys_status().path`.) |
| `cmd_games_library_plan` | `target, request: { only[], exclude[], pin{appId: version}, include_dlc, include_installs, no_updates, storage: "nand"\|"sd"\|"auto" }` | `{ plan_hash, plan: { actions[], queue[], blocked[], totals, space, warnings[] } }`. `space = { nand: B, sd: B }` (same `B = { needed_bytes, free_bytes, over_by_bytes, fits }` as the install plan): `needed_bytes` is everything the policy wants on that storage (the queue plus what was blocked for lack of space), so `over_by_bytes` is how far over the free space the whole wish list is; `free_bytes` is the card's real free space (also for `storage: "auto"`, which puts a game on the card when it fits there). An action is `{ kind: "install"\|"update"\|"add_dlc"\|"orphan_in_library"\|"installed_not_in_library"\|"outdated_but_no_source", application_id, title_id, from_version, to_version, reason, package: { path, source, size_bytes, compressed, display_hint }, storage: "nand"\|"sd", bytes, verdict: { installable, refusals[], warnings[], bytes_to_copy, needed_bytes, free_bytes, over_by_bytes, no_space }, selected }`. `no_space` marks an action refused for lack of space (it is in `blocked[]` with its size in `bytes`: the GUI can show it as "does not fit" and suggest what to deselect). `queue[]` steps `{ order, application_id, package, storage, title_ids[], bytes, installs_whole_package }` are what to install, in order. Needs a scanned library (`not_found` otherwise). |

### Add, update, remove, move

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_install_plan` | `target, packages[], options: { reinstall?, allow_downgrade?, keep_required_system_version?, to_sd? }` | `{ packages: [{ package, shape, size_bytes, needed_bytes, plan }], installable, bytes_to_copy, space, refusals[], deselect_to_fit[], plan_hash }`. `plan = { titles[{ title_id, version, kind, action: "add"\|"upgrade"\|"skip"…, steps[] }], refusals[{ code, title_id, message }], warnings[], bytes_to_copy, needed_bytes, free_bytes: number\|null, over_by_bytes, tickets_to_add }`. **Space** (any number of packages, one `plan_hash`, one delta): `space = { nand: B, sd: B }` with `B = { needed_bytes, free_bytes: number\|null, over_by_bytes, fits }`; `nand` is the console storage, `sd` the memory card (needs `sd_root`; free is `null` when unknown, which never refuses). Only the storage the install goes to (`options.to_sd`) has `needed_bytes` (for the card it includes the 0x4000-byte header every file carries); the other shows its free space. `over_by_bytes` is 0 when it fits. Each package alone may fit while the selection does not: then `refusals[]` holds one `{ code: "no_space", message }` for the whole selection (`installable: false`) and `deselect_to_fit[]` lists package paths to leave out, biggest first, just enough to fit. A single package too big on its own has the same numbers in its own `plan` and a `no_space` refusal whose message reads "N bytes are needed but only F are free (over by O)". Per-item sizes: `packages[].needed_bytes` (bar segments) and `size_bytes` (file size). |
| `cmd_games_install_build` | `target, packages[], options, output: { delta_out?, write_image_directly?, timestamp? }, confirm` | `BuildResult`: `{ plan_hash, delta: { path, ranges, bytes, delta_id }\|null, report, note }`. `to_sd` installs also write the SD content files on the mounted card (the note says so). |
| `cmd_games_uninstall_plan` | `target, title_id, options: { keep_tickets? (true), cascade? (true), unverified_ok?, export_first? (false), export_dir? }` | `{ plan: { application_id, removes[], removes_application, steps[], refusals[[code, message]], warnings[] }, plan_hash, game, export }`. `game` is what the confirmation shows (see "Remove: protection and bulk"). |
| `cmd_games_uninstall_build` | `target, title_id, options, output, confirm` | `BuildResult` (the removal's own report at the top of `report`, plus `exports[]`, `sd_cleanup`). With `options.export_first` the game is exported first. A game stored on the memory card **keeps its files there**: nothing on the card is deleted by this step (see `cmd_games_uninstall_finish`). |
| `cmd_games_uninstall_bulk_plan` | `target, items: [{ title_id, cascade? (true) }], options` | `BulkUninstallPlanView`, see below. |
| `cmd_games_uninstall_bulk_build` | `target, items, options, output, confirm` (= the bulk `plan_hash`) | `BuildResult`: ONE delta for all items. |
| `cmd_games_uninstall_finish` | `target, title_id, confirm` (= the title id) | After the removal's delta was applied: deletes the removed games' files from the memory card and takes them out of the SD content database. `{ application, titles[], already_complete, report: { database_entries_removed, files_deleted, files_kept }, journal_warning? }`. Call it once with any title of the removal, bulk or not; calling it again, or for a removal with nothing on the card, succeeds with `already_complete: true, report: null`. `refused` while the console still lists the game (apply the delta first). Files another game's content list still names are kept (`files_kept`). `confirm` repeats the title id. |
| `cmd_games_move_plan` | `target, title_id, to: "nand"\|"sd"` | `{ plan: { application_id, to, records[], steps[], refusals[[code, message]], warnings[], bytes_to_copy, lab_verified }, plan_hash }`. Needs the card mounted (`sd_root`). |
| `cmd_games_move_build` | `target, title_id, to, options: { fast? }, output, confirm` | `BuildResult`: copies the game's files to the other storage (writes the card's files on the mounted card) and puts the console-side changes in a delta. **Undoing a move is moving the game back**: call plan/build/apply/finish again with the other `to`. |
| `cmd_games_move_finish` | `target, title_id, to, options, confirm` (= the title id) | `{ application, pending[], report, already_complete?, journal_warning? }`: after the move's delta was applied, removes what is left on the old storage (writes the card's files only). **Safe to repeat**: when nothing is left to do (always the case for a move to `sd`, whose cleanup is inside the delta) it succeeds with `report: null, already_complete: true` instead of refusing. |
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
  "totals": { "games": 1, "records": 3, "frees_bytes": 0, "sd_card_titles": 0 },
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
| `cmd_games_delta_apply` | `path, confirm` (= `delta_id`), `undo_out?` | `{ applied, undo_file, output }`. Errors: `helper_missing` (hint = setup command), `unsupported` (not Linux; the delta is complete, apply it on Linux), `refused` (card changed, main card, or the undo file of a change whose finish step already ran: a finished move, or a finished removal of a game on the memory card; the message says what to do instead and `hint` is `move_plan` for a move), `confirmation_required`. |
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

### Card health and firmware

| Command | Arguments | Result |
| --- | --- | --- |
| `cmd_games_card_health` | `target, verify?: number` | `HealthReport`: `{ overall, headline, findings: [{ code, severity: "good"\|"info"\|"advice"\|"warning"\|"problem", title, what_happened, still_safe, what_to_do, details[], bytes, safe_fix }], storage[], space_map[], suggestions[], safe_fixes, repairs[], not_checked[] }`. Read-only; the three plain-language fields are meant to be shown as written. |
| `cmd_games_fix_plan` | `target` | `{ safe_fixes: { archive_bits[], empty_hash_folders[] }, findings[], archive_bits, empty_folders, fixable, plan_hash }`. Read-only. Only the SAFE clean-ups of the health check, on the console storage: a missing archive marker on a content folder, and empty hash folders. `findings` are the health findings that have `safe_fix: true`; `fixable: false` means nothing to do (building is then `refused`). The memory card is not read, so the plan does not depend on whether it is mounted. |
| `cmd_games_fix_build` | `target, output, confirm` (= `plan_hash`) | `BuildResult` with `report = { archive_bits_set, empty_folders_removed }`. Writes a **delta file only** (never the card; the main card is refused). Then `cmd_games_delta_apply(delta)`; the undo file it saves puts the card back (`cmd_games_undo`). There is no finish step: a safe fix has nothing on the mounted card to tidy up. |
| `cmd_games_firmware_status` | `target` | `{ installed: "23.5.0"\|null }` |
| `cmd_games_firmware_plan` | `target, firmware_dir, hardware: "mariko"\|"erista"` | `{ nca_to_add, bytes_to_add, nca_to_remove, … }` (read-only). Writing a firmware is only available on an image file through the `firmware-install` command line tool; it is not offered for a card here. |

## MCP tools (same functions, JSON in and out)

Read-only (always): `cards`, `helper_status`, `keys_status`, `installed_titles` (`metadata: false` skips names
and icons), `title_detail`, `install_plan`, `uninstall_plan`, `uninstall_bulk_plan`, `move_plan`,
`library_scan`, `library_plan`, `package_inspect`, `delta_info`, `delta_verify`, `sd_ls`, `card_health`,
`fix_plan`, `firmware_status`, `firmware_plan`, `undo_files`. With `--allow-write`: `install_build`,
`uninstall_build`, `uninstall_bulk_build`, `uninstall_finish`, `fix_build`, `move_build`, `move_finish`,
`apply_delta` (also used to undo), `export_nsp`. Every write tool needs `confirm` (the plan hash, the
delta id or the title id, as in the commands above); paths (`export_dir` too) must be inside
`--allow-root` folders. Arguments are snake_case (`title_id`, `delta_out`, `export_first`); the bulk tools
take `items: [{ title_id, cascade }]`. Results are `{ content: [text], structuredContent: <the JSON above>, isError }`.

## Limits

* Raw card writing (apply, undo) is Linux only and needs the one-time helper; build steps work everywhere.
* A move writes the memory card's files directly while building; a delta applies the console side. Run
  `move_finish` after the delta was applied (the queue does it for a queued move). Moving back is the undo.
* The same holds for removing a game stored on the memory card: its files are deleted by
  `uninstall_finish`, after the delta was applied. Only changes built by the app (GUI, MCP, queue) are in the
  finish journal; one made with the command line is not, so its undo file is not recognised as unsafe once
  finished (the command line refuses to remove an SD game together with `--delta-out` for that reason).
* Export first needs free space in the export folder (the plan says how much) and refuses to overwrite.
* Firmware install is not offered for a card.
* Library scans read headers only; `library_plan` needs a scan first.
* Cancelling stops at stage boundaries, not in the middle of one file copy.
