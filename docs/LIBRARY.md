# Package library and update planner

`core/library.rs`, CLI `library-scan` and `library-plan`. Read-only apart from the index and the optional
configuration file.

The same engine has two more faces (`core/api.rs`): the Tauri commands `cmd_games_library_config`, `cmd_games_library_set_config`,
`cmd_games_library_scan` and `cmd_games_library_plan` (the Add games and Update my games screens; arguments and results in
`docs/API_SURFACE.md`) and the MCP tools `library_scan` and `library_plan`. The API's plan also reports `space` per storage and marks
an action that does not fit as `no_space` (it appears in `blocked` and can be shown as "does not fit"). The queue the plan
produces is installed with `install_plan` / `install_build` (several packages, one delta) or put on the persistent queue
(`core/queue.rs`).

## Rule: names never decide anything

What a package is (base game, update or DLC, which application it belongs to, which version) comes only from
its content meta (cnmt) via `core/nspfile.rs`. The file name is kept as `display_hint` for people. Tests
(synthetic packages and real files) cover a DLC named like a base game, an update named `game.nsp` and wrong
version tags in names. The application id of a patch or add-on is the meta's related id; only when a meta has
none is it derived from the title id's layout (`application_id_from_meta: false`).

## The game library and streaming (added 2026-11-28)

`core/gamelibrary.rs` groups the index into one entry per GAME (see docs/API_SURFACE.md "Game library"). To name and picture each game the scan also reads
the Control content of every base or update package once (`IndexedControl`, kept in a `controls` sidecar of the index keyed by package path and valid while the
package keeps its size and modification time; `INDEX_VERSION` is unchanged, an older index gets its names on the next scan; add-on-only packages carry none).
`scan_with(..., Some(&NameReading { icons }))` does it and `scan` (the old entry point) does not. While it runs, `ScanProgress` carries `found`
(`games`, `updates`, `extras`, `damaged`), the `discovered` titles since the last event, and a short friendly `name`; the walk reports files seen. Each source has a
`purpose` (`games` by default; `firmware`, `apps`, `themes` are never scanned). The first scan after this change reads the Control NCAs (about 102 on the owner's
library), later ones none.

## Sources (`library.json`)

The command line reads `<workspace>/configs/library.json` and writes `library-index.json` beside it. The GUI and the MCP server use the
user config folder (`switch-sd-mgr/library.json` under `XDG_CONFIG_HOME` or `~/.config`; `APPDATA` on Windows) and cache folder for the index.

```json
{ "version": 1,
  "sources": [
    { "label": "games-share", "path": "/home/me/Shares/Games/Switch", "priority": 5,
      "enabled": true, "include": ["*.nsp", "*.xci"], "exclude": ["*/Demos/*"], "purpose": "games" } ] }
```

Labels are unique (case-insensitive); priority runs from -1000 to 1000 (higher wins when the same title and
version is in two sources, and when sources overlap the higher priority claims the file); globs match the file
name or the path below the source (case-insensitive). The file is validated on load and written atomically,
owner-only. `--root PATH` (repeatable, the first has the highest priority) overrides the file; `--save-config`
writes the roots to it.

## `library-scan`

Walks the enabled sources (`.nsp .nsz .xci .xcz`) and inspects each package by headers only (`nspfile`, with
`prod.keys` for the meta NCAs). The index (`library-index.json`, owner-only, atomic) stores per package: path,
source, size, mtime, container, compressed flag, problems or read error, every title (id, version, meta type,
application id, required system version, contents with sizes) and the tickets (key type, signature type, rights
id). Cache key: (path, size, mtime). Rescans read only new or changed files and drop files that vanished from
a readable source; an unreadable source keeps its entries and shows as `UNREADABLE`. The index is saved every 25
packages, so a stopped scan resumes. API: `scan(config, index_path, keys, ScanOptions{rescan, limit,
flush_every}, ScanControl{cancel: &AtomicBool, progress: &dyn Fn(&ScanProgress)})`.

Measured on the real library (530 packages over a network share, headers only): cold scan 64 s, warm rescan
30 s (all of it walking and stat-ing the share, 0 packages read).

## Aggregation

`aggregate(index, priorities) -> LibraryView`: per application the base, update and add-on candidates, best
first. Order: usable before damaged, then highest version, then source priority, then plain before compressed,
then path. A damaged package therefore never beats a usable one (a deliberate deviation from "highest version
first"). XCZ/NSZ containers list the partition sizes of the uncompressed original, so that one complaint is not
damage for them. Issues: `duplicate_title`, `damaged_package`, `addon_without_base`, `update_without_base`,
`no_titles`.

## `library-plan`

`plan(view, index, PlanEnvironment{installed, firmware, free_nand, free_sd, free_ticket_slots, keys},
PlanPolicy) -> LibraryPlan{actions, queue, blocked, totals, warnings}`. Actions (kind, application, title,
from/to version, reason, chosen package, storage, bytes, install-plan verdict, `selected`):

| kind | meaning |
| --- | --- |
| `install` | a base game in the library that is not installed (listed always; selected with `--include-installs` or by naming it in `--only`) |
| `update` | a newer update than the installed one, or an update for a base installed without one (selected unless `--no-updates`) |
| `add_dlc` | DLC that is not installed, or a newer version of installed DLC (always listed; selected with `--include-dlc`) |
| `orphan_in_library` | library items whose base game is nowhere (library or emuMMC) |
| `installed_not_in_library` | an installed game with no package at all (cannot be reinstalled) |
| `outdated_but_no_source` | the console's version records mention a newer update than installed and than anything in the library |

Policies: `--only`, `--exclude`, `--pin APP=VERSION`, `--include-dlc`, `--include-installs`, `--no-updates`,
`--storage nand|sd|auto`, `--no-deep`. Storage: updates and DLC follow the installed base's storage; new
installs follow `--storage` (auto: SD when `--sd` is given and has room, else NAND). Every selected action is
judged by `installplan::plan` on exactly its title (with the package's NCA headers read when `--deep`, the
default, which catches missing keys and ticketless encrypted content); a refused or oversized action goes to
`blocked` and is not queued. Free space is tracked cumulatively per storage. The NAND free space is not
measured yet (warning).

The queue is ordered: per application the base, then the update, then the DLC; consecutive titles from the same
package merge into one step, and `installs_whole_package` flags a step whose package holds more titles than the
step wants (the installer installs everything in a package).

## Real result (TESTSD emuMMC, 51 applications, library 56 applications; measured early on 2026-11-27, numbers are a snapshot)

15 installs listed (none selected), 2 updates (Skyrim on the SD side v65536 -> v393216, Stardew Valley v262144
-> v917504), 4 DLC to add (exactly the four Pokemon Quest DLC that are not installed; Expedition Pack is
installed and the update is current, so no update), 11 installed games with no package, 1 orphan (251 add-ons
and an update without a base game). The planner takes 27 s including the NCA header reads for the six queued
packages.

## Limits

- An update or DLC for a game whose base is recorded on the SD side of a *different* card (the clone's other
  49 apps) is planned for the SD root given with `--sd`, which does not hold that game's content.
- NAND free space is measured by the API and MCP plan (read from the card's USER partition) but not by the command line
  `library-plan` (a warning there); SD free space comes from the mounted root.
- Compressed sources (NSZ/XCZ): the installer and the default library planner accept them. The package is streamed through the
  NCZ reader and the decoded bytes are checked against the content id. Real-data install proof is an NSP repacked as NSZ on a
  rehearsal image; NSZ/XCZ/XCI header/plan coverage does not establish a real-card install for every format.
- Version comparison of DLC and updates is numeric on the meta version; there is no online catalogue of the
  newest release (the planner only knows what the sources and the console's records show).
- Entries of a source that is offline stay in the index (it keeps planning from them).
