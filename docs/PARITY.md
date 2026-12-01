# Feature parity and gaps: console content management

Scope: installing, listing, moving and removing games, updates and DLC on a modded Switch, compared with Sphaira and the
other tools people use. Everything about other projects is sourced in section 5; claims I could not confirm
are marked **(unverified)**.

**Historical update, 2026-11-27.** The table and sections below were written in the morning, when the GUI had no
game screens and there was no MCP server. Since then: the game manager screens exist and run on the real Tauri commands (My
Games with names, icons, search, sort and filter; Add games; Update my games; Make room; Card health; Waiting list), the MCP
server exists (21 read-only and 10 write tools), compressed packages install, there is a persistent queue, move is built and
proven on the real console, uninstall has export-first and bulk selection, and the install planner has a space check. The "This
project today" and "Gap" cells below were updated to match; the older wording of a row is kept where it still explains the
gap. "Hardware-proven" is used only where a console lab confirmed it; everything else is implemented and replay-tested. Open
items are in `Todos.md`.

**Current implementation evidence (2026-11-30):** the Rust range writer was used on `SWITCHTEST` for install and uninstall
deltas on 2026-11-28; the separate care-file writer was proven for add, replace, verify, exact undo and changed-byte refusal on
2026-11-29. The browser UX audit used mock data; first-run/native presentation and the supplied share's 541-path completeness
remain to be checked.

Priority: **P0** must have for a premium release, **P1** should have, **P2** nice to have.

## 1. Feature table

| Feature | Sphaira / others | This project today | Gap | Note |
| --- | --- | --- | --- | --- |
| Install from local files (SD, PC folder) | Sphaira: SD, gamecard, FTP, USB, MTP, HTTP ([S1][S2][S3]); DBI, Awoo, Tinfoil: SD/USB/network ([S5][S6]) | `install` reads NSP, NSZ, XCI and XCZ from any mounted path; games installed this way start and move on the real console (Quest base + update + DLC, Big Pharma, ASTRONEER base + update); GUI: Add games wizard | none for local files | Works from the PC, so no console menus. |
| Install from network shares | DBI/Tinfoil/Awoo: HTTP index or shop; Ownfoil serves a library as a shop ([S5][S6][S9]) | Mounted shares (SMB/NFS) work as plain paths; no URL source | HTTP(S) directory index source: **P1** | Shares already covered; direct HTTP is for servers without a mount. |
| Install over USB / MTP / FTP | Sphaira: Tinfoil USB protocol, FTP, MTP incl. folders ([S1][S2]); DBI: MTP, USB, HTTP ([S5]) | Not applicable (we write the card from the PC) | none | Deliberate: no console in the loop. Do not build. |
| NSP and XCI | all | NSP and XCI plain install | GUI: **P0** | Meta type comes from the cnmt, never the file name. |
| NSZ / XCZ (compressed) | Sphaira, DBI, Awoo: install directly ([S1][S5][S6]); nsz is the reference tool ([S8]) | Streaming NCZ reader, `package-verify` proven on a real NSZ and XCZ; the installer streams NSZ/XCZ/XCI into NAND and SD (byte-identical content proven on a repacked real NSP) | none | Decoded sizes feed the space check and the content database. |
| Install to NAND and SD | Sphaira/DBI/Tinfoil: both (a fork note mentions a NAND option) ([S5][S7]) | Both, hardware-proven | none | SD path writes the SD seed-encrypted files from the PC. |
| Move between NAND and SD | Console: Data Management > Move ([S10]); DBI/Sphaira: **(unverified)** | `move` and `move-plan` (`core/mover.rs`), `move-repair`, GUI "Move to the memory card / console storage" and "Move back"; proven on the real console and card, including a deliberately half-done move repaired | none for the move; `move-repair` has Tauri command, MCP and CLI faces (plain choice names) but no screen yet (**P1**) | Copies content to the other storage, rewrites the record's storage id, deletes the source after a verified copy. |
| Uninstall a title, update or DLC | Sphaira: per-meta delete then rebuilds the record (source read earlier in this session); DBI: delete, orphan cleanup **(unverified)** | `uninstall`: DLC, update, whole game, cascade; NAND and SD base confirmed on console, replayed against four lab captures; GUI single and bulk removal with an optional verified NSP export first and a confirmation naming each game (no undo, by decision); the memory-card finish step proven on the real card | SD add-on/update removal and ticket removal still unconfirmed: **P1**; the command line `uninstall` is image-only | Tickets are kept by default, like the console. |
| Orphan and stale content cleanup | DBI: "cleanup orphaned files" **(unverified)**; console: none | `installed-titles` reports records missing from the content database and content meta nobody references; `sd-ls` lists SD NCAs; no cleanup action | Cleanup tool: **P1** | See premium ideas: content without records, records without content, empty hash folders, placeholders. |
| Ticket management | DBI: browse and delete tickets **(unverified)**; Goldleaf and Tinfoil: ticket tools **(unverified)** ([S7]) | Tickets listed by `installed-titles` (slot, key type); install normalizes and reuses slots; removal only via `uninstall --keep-tickets false` (unverified on console) | List, import, remove UI: **P1** | Keep default "never remove tickets". |
| Title list with icons, names, publisher, display version, size, storage | Sphaira games menu loads control data in a thread ([S3]); Ryujinx list shows version, id, size ([S11]) | Names, publishers, display versions, icons and size breakdown from the Control NCA (`title-info`, My Games grid and list) | none | Languages and region: see the multi-language row. |
| Update and DLC detection against available packages | Sphaira: update and DLC checker in the game content menu ([S3]); Switch-Library-Manager: missing updates and DLC from titledb ([S4]); Ownfoil: sections for new, DLC, updates ([S9]) | Library index and plan (`library-scan`, `library-plan`, Update my games): updates, missing DLC and installs from several sources by cnmt data, with a space check | Online version source as a second opinion: **P2** | See `docs/LIBRARY.md`. |
| Install many files as a queue | Sphaira/DBI: multi-select, whole folders over MTP ([S2][S5]) | Persistent resumable queue (`core/queue.rs`, Waiting list screen): one heavy job at a time, crash-tested at every checkpoint; installs, removals and moves | Adding jobs from the GUI: **P1** | The GUI can run and clear the list; jobs are added from the command line. |
| Verify / integrity check | Awoo fork: NCA header signature check before install ([S6]); nsz and NSCB verify hashes ([S8]) | Package hash check against content ids; export re-hashes every NCA; `sd-ls --verify`; `card-health --verify N`; no "verify all installed" screen | Verify-installed command and UI: **P1** | Byte-exact is our strength; expose it. |
| Export to NSP, XCI, NSZ | Sphaira: export from the games menu (source read earlier); NSCB converts ([S8]) | `nsp-export` NAND and SD (also used by export-first removal): every NCA byte-identical to the original, ticket/certificate container normalised, so the whole NSP is not byte-identical | XCI and NSZ output: **P2** | NSP export is enough for most. |
| Game-card dump / install from card | Sphaira: gamecard install menu ([S1]) | none | **P2** | Needs the console; out of scope for a PC tool. |
| Save data backup and restore | DBI: browse and delete saves ([S5]); Sphaira data management menu 1.0.7 ([S1]) | CLI `backup` covers SD config and save folders; no emuMMC save extract/restore | Separate feature area: **P2** | We can already read and write saves (`save-*`); do not mix with install work. |
| Firmware management | Not offered by these tools | `firmware list/check/download` and offline `firmware-install` into an emuMMC image, hardware-proven; the GUI shows the installed version and a read-only plan, writing to a card is not offered | Firmware install through the delta writer and a GUI flow: **P0** | Our unique feature. Since 2026-11-28 the engine also answers "what should this card run?" read-only (`care_status`, `firmware_latest`: newest official version, what the latest Atmosphere and Hekate support, "stay on" when a newer one is not supported yet, no hard-coded list); the verified download into a card's `firmware/` folder is still to build (DESIGN_SD_CARE Phase 6). Since Phase 2 (2026-11-28) the same engine feeds the My SD screen, and online facts survive GitHub's rate limits (web feeds first, remembered "try again at", cache). |
| Keep a card's start-up files and apps current (Atmosphere, Hekate, homebrew) | AIO Switch Updater and the Homebrew App Store update on the console; Hekate and Atmosphere ship their own zips | Built (2026-11-28, DESIGN_SD_CARE section 25): `care_plan`, `care_build`, `care_apply`, `care_verify`, `care_undo`, `care_runs` on every face and My SD's buttons; every download proven, the Home Menu themes switched off first and named in advance, a journal on the card, the old files saved on the computer, an exact undo, the card's own record of where things came from. Tested on temporary folders, including a stop at every step of an apply | The lab on the real `SWITCHTEST` (pending); the system software download (Phase 6); update all cards and a blank-card setup (Phase 5); libget's records (layout unverified) | Our advantage: the PC does it, with a plan first and a way back. |
| Controller-less operation from a computer | Ownfoil/NS-USBloader need the console running a client ([S6][S9]) | Everything runs on the PC against the card | none | Our advantage. |
| Batch actions, search, sort, filter | Sphaira sort and filter (homebrew tab) ([S1]); Ryujinx/Switch-Library-Manager lists ([S4][S11]) | My Games search, sort, filter chips, favourites and bulk selection | none | |
| Multi-language titles, region | Sphaira/Ryujinx show localized names | `title-info` reads the NACP and lists the supported languages; the screens show one name (American English first) | Language choice in the GUI: **P1** | NACP carries all languages. |
| Favourites, tags | none of the installers; library managers have ignore lists ([S4]) | Favourites (kept on this computer) in My Games; no tags, no ignore list | **P2** | Ignore/pin lists matter for auto-update (below). |
| Duplicate detection | Switch-Library-Manager: duplicates and old updates ([S4]) | Planner reuses already-registered content; `card-health` reports copies on both storages and files stored twice; no library-wide duplicate scan | **P1** | Same NCA in NAND and SD, two versions of a patch, duplicate packages in the library. |
| Game library as one row per game (cover, name, base and update version, extras have of known, size, state), hundreds of games | Switch-Library-Manager: a table of games with missing updates and DLC from titledb ([S4]); Sphaira lists installed titles only | Built (2026-11-28): `library_folders`, `library_list`, `library_game`, `library_select` on every face; the Game library screen (folders with a purpose, a streaming scan that fills a windowed list, search, filters with live counts, sort, grouping, a detail drawer with every part) and the per-game Add games step. Names, covers and version labels come from each package's own Control content, never from a file name. | Online "newer version exists" check (titledb, opt-in): **P2** (DESIGN_SD_CARE phase 8); tools to tidy names and consolidate folders: phase 8 | Verified on fixtures and the mock engine; not yet run on the owner's real 530-package share (the first scan after this change reads about 102 Control NCAs, a few minutes over the network). |
| Free-space management, "what can I delete" | Console shows usage only ([S10]) | Make room (space map per game, advisor ranked safe / low / careful, leftovers), install space check with deselect-to-fit | Orphan cleanup actions and "verify all": **P1** | See premium ideas. |
| Safety: dry runs, undo, deltas, rehearsal images | Not found in any of the tools above | `install-plan`/`uninstall-plan`, refusal rules, copy-on-write delta, undo files, label addressing, rehearsal images, replay tests against console captures | none | Our advantage. |
| MCP server | none | `switch-sd-mgr mcp`: 21 read-only tools and, with `--allow-write`, 10 plan-confirmed write tools (`core/mcp.rs`, docs/API_SURFACE.md) | none; no queue tool | Writes need the plan hash or delta id as `confirm`. |

## 2. Where this project is already better

- **No console needed.** Install, uninstall, firmware update and inspection all happen on the PC; no menu navigation, no USB host mode.
- **Byte-exact verification.** Every NCA is checked against its content id on install and export; exports match original NSPs byte for byte; the uninstall replays match four console captures.
- **Plans first.** `install-plan` and `uninstall-plan` show what will be added, kept, refused (personalized tickets, damaged, compressed, no space, downgrade) before anything is written.
- **Safe writes.** Card writes go through a delta with the old bytes saved; the apply step refuses if the card changed. A removal has no user-facing undo by decision (export first, a confirmation naming each game, bulk selection); a move is undone by moving back.
- **Classification from the package.** Base, update and DLC come from the cnmt meta type and rights ids, not from file names ([S9] shows the file-name-dependent approach Tinfoil shops take).
- **SD management from the PC.** SD content is decrypted, listed, verified and written with the console's own SD seed; no installer app does this offline.
- **Multi-source library** (built, section 3): nobody else combines several shares with cnmt-level matching against what the card actually holds.

## 3. Premium additions, ranked

Status (2026-11-27): 1 (game manager with metadata), 2 (library index and diff), 5 (queue with resume) and 7 (MCP server, with other tool names than sketched: `library_plan`, no `verify` tool) are built. 3 is partly built: space map, advisor, leftovers, health findings with safe fixes (archive bits, empty folders) and move exist; orphan cleanup actions, duplicate scan across the library and a FAT repair action do not. 4 (automatic runs) has its building blocks (pins, per-title exclusion, dry run, space check) but nothing runs on a schedule. 6 is partly built (NSP copies are made by export-first removal; no stand-alone export screen and no verify-all). 8 (ticket tools, ignore lists) is not started.

1. **Game manager with real metadata (P0).** Read the control NCA for name, publisher, display version, languages and icon (cached); show NAND/SD badge, per-title size including update and DLC, ticket state and warnings. Grid and list, search, sort, filter by storage, kind, missing update, missing DLC.
2. **Library index plus diff (P0).** Scan one or many sources (local folders, mounted shares), cache cnmt facts (not just names), group base/update/DLC by application id, then answer: what is installable, what is outdated, what DLC is missing, what is duplicated. This is Switch-Library-Manager's idea ([S4]) but matched against the card, not a folder.
3. **SD-card management (P0/P1).**
   - Space map per game (content, update, DLC, saves) and card capacity forecast ("this queue leaves 4 GB free").
   - Find SD content no record references and records whose SD content is gone (extends `installed-titles` and `sd-ls`).
   - Duplicate NCAs across NAND and SD; empty hash folders (the console leaves them after uninstall: not harmful, but listable).
   - NAND vs SD balancing advisor and one-click **move**.
   - "What can I delete" advisor: largest games, longest unplayed (play stats are in the ns record header), content that exists elsewhere in the library (so it can be reinstalled).
   - FAT health integration: archive-bit check (`archive_bits_pending` already reported by `install`), cross-link detection and the repair tool behind a confirmed action.
4. **Automatic update and DLC from multiple sources (P1, after 1 and 2).**
   - Ordered source list (for example server share A, share B, local folder) with a priority; the best version across sources wins by cnmt version, never by file name.
   - Per-title pin and ignore lists; DLC allow/deny lists (some DLC are big or unwanted).
   - Always a dry-run plan first with sizes, free space and refusals; apply as a queue; optional schedule that only prepares plans and asks before applying.
   - Optionally verify each package before install (`package-verify`).
5. **Queue with resume (P0).** Persistent job list, one heavy job at a time, per-item results, safe to interrupt (the delta pipeline already makes the card change atomic per delta).
6. **Verify installed content (P1)** and export a title to NSP from the GUI.
7. **MCP server (P1).** Tools: `cards`, `installed_titles`, `install_plan`, `uninstall_plan`, `library_diff`, `verify`; write tools (`install`, `uninstall`, `apply_delta`) only after a plan id has been approved by the user. Never expose raw device paths or arbitrary files.
8. **Ticket tools (P1)** and standalone import; **title ignore/favourites (P2)**.

## 4. Platform issue: writing the card

**Status (2026-11-30):** option C below is implemented as `delta-apply` / `delta-undo` (`core/deltaapply.rs`, `core/cardapply.rs`, `platform/`) for Linux, Windows and macOS. The Rust writer was exercised on Linux `SWITCHTEST` on 2026-11-28; Windows and macOS remain compiled only. The separate card-file care writer also has focused real-FAT proof (2026-11-29). The original problem statement follows.

Raw writing began Linux only, with a shell script that needed a block device, `sudo` and Linux `lsblk`/sysfs. The CI builds Windows and macOS too, so a GUI that wants to apply installs needs an answer there.

| Option | Pros | Cons |
| --- | --- | --- |
| A. Image-file workflow only | Works everywhere, no privileges | Needs a full 31 GB image copy first and a whole-image write back; slow, error-prone |
| B. Delta export, apply manually | Deltas are small and already verified; no new code | User must run an OS tool; no safety gates unless we ship them |
| C. Cross-platform `apply-delta` inside the Rust binary, elevated per OS | One implementation of the gates (label, size, signature, old-bytes check, undo file); the same tested code path | Per-OS device discovery and elevation: Windows `\\.\PhysicalDriveN` with UAC, macOS `/dev/rdiskN` with the authorization prompt, Linux `pkexec` or the sudoers helper; needs real hardware tests on each OS |

**Recommendation:** C, delivered in two steps: first make delta export (B) a first-class GUI action with a copy-paste Linux command (works today), then port `apply-delta` into the binary as a subcommand with the same gates, keeping Linux on the proven script until the port has passed a real-card test on each OS. Do not offer card writing on an OS until that test has passed there (everything else, including planning, export and library features, is platform independent).

## 5. Sources

Sphaira: the project moved from ITotalJustice to the NaGaa95 repository (original unmaintained); latest versions found are 1.0.x. Release notes and descriptions below; the install and delete call sequences quoted as "source read earlier in this session" come from `yati.cpp`, `ns.cpp` and `game_menu.cpp` of ITotalJustice/sphaira as summarised in `docs/FORMATS.md` ("Sphaira / libnx reference").

- [S1] Sphaira on GameBrew (features, install sources, 1.0.7 notes incl. Data Management menu, NTFS USB): https://gamebrew.org/wiki/Sphaira_Switch and https://www.gamebrew.org/index.php?title=Sphaira_Switch
- [S2] Sphaira release notes (FTP, MTP folder installs, HTTP, GitHub menu, install progress, boost mode): https://newreleases.io/project/github/NaGaa95/sphaira/release/1.0.3 , https://github.com/ITotalJustice/sphaira/releases
- [S3] Sphaira 0.10.0 games menu rework (control data loaded in its own thread) and the update and DLC checker note: https://newreleases.io/project/github/ITotalJustice/sphaira/release/0.10.0 , https://newreleases.io/project/github/ITotalJustice/sphaira/release/0.11.3
- [S4] Switch-Library-Manager (missing updates and DLC, organize/rename, ignore lists, titledb, local scan only): https://github.com/trembon/switch-library-manager/blob/master/README.md , https://gamebrew.org/wiki/Switch_Library_Manager
- [S5] DBI: https://github.com/rashevskyv/dbi , https://gamebrew.org/wiki/DBI_Switch (installs NSP/NSZ/XCI/XCZ over MTP, USB, HTTP; virtual drives; orphan and ticket tools are mentioned in a third-party summary and are **unverified**)
- [S6] Awoo Installer and NS-USBloader: https://gamebrew.org/wiki/Awoo_Installer_Switch , https://github.com/developersu/ns-usbloader/blob/master/README.md , comparison of installers: https://spiritual.gitbook.io/switchstuff/comparison/title-installers
- [S7] Tinfoil overview and forks (title management, NAND option, titledb): https://github.com/tiliarou/tinfoil-1 , https://switchbrewdocs.readthedocs.io/en/latest/tinfoil/setup.html ; Goldleaf wiki (ticket and content tools **unverified**): https://github.com/XorTroll/Goldleaf/wiki
- [S8] nsz and NSC_BUILDER (compress, decompress, verify; nsz-rs handles NSP/NSZ only): https://github.com/nicoboss/nsz , https://pypi.org/project/nsz/4.2.0/ , https://docs.rs/crate/nsz-rs/0.3.0 , https://github.com/julesontheroad/NSC_BUILDER
- [S9] Ownfoil (self-hosted Tinfoil shop; clients include Sphaira; TitleDB; folder and file-name conventions for updates and DLC): https://github.com/luketanti/ownfoil , https://raw.githubusercontent.com/a1ex4/ownfoil/master/README.md , https://www.github.com/a1ex4/ownfoil/issues/24 . NX-Shop was not found by name; **unverified**.
- [S10] Nintendo: moving software data between system memory and microSD, archiving: https://en-americas-support.nintendo.com/app/answers/detail/a_id/49231
- [S11] Ryujinx/Ryubing per-game Title Update and DLC managers (community guides, approximate): https://mintlify.wiki/yakushabb/mirror-ryujinx/user-guide/dlc-and-mods , https://retrodeck.readthedocs.io/en/latest/wiki_archive/ryubing/ryubing-guide/
