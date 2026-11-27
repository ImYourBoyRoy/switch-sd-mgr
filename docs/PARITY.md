# Feature parity and gaps: console content management

Scope: installing, listing, moving and removing games, updates and DLC on a modded Switch, compared with Sphaira and the
other tools people use. "Today" means this repository on 2026-11-27: the CLI and core library are strong, the GUI has no
game, firmware-install or SD-management screens, and there is no MCP server (README and `docs/TOOLKIT_ROADMAP.md` call
it "planned, read-only tools only"). Everything about other projects is sourced in section 5; claims I could not confirm
are marked **(unverified)**.

Priority: **P0** must have for a premium release, **P1** should have, **P2** nice to have.

## 1. Feature table

| Feature | Sphaira / others | This project today | Gap | Note |
| --- | --- | --- | --- | --- |
| Install from local files (SD, PC folder) | Sphaira: SD, gamecard, FTP, USB, MTP, HTTP ([S1][S2][S3]); DBI, Awoo, Tinfoil: SD/USB/network ([S5][S6]) | CLI `install` reads NSP and XCI from any mounted path; proven on a real card (Quest on NAND, Big Pharma on SD) | GUI missing: **P0** | Works from the PC, so no console menus. |
| Install from network shares | DBI/Tinfoil/Awoo: HTTP index or shop; Ownfoil serves a library as a shop ([S5][S6][S9]) | Mounted shares (SMB/NFS) work as plain paths; no URL source | HTTP(S) directory index source: **P1** | Shares already covered; direct HTTP is for servers without a mount. |
| Install over USB / MTP / FTP | Sphaira: Tinfoil USB protocol, FTP, MTP incl. folders ([S1][S2]); DBI: MTP, USB, HTTP ([S5]) | Not applicable (we write the card from the PC) | none | Deliberate: no console in the loop. Do not build. |
| NSP and XCI | all | NSP and XCI plain install | GUI: **P0** | Meta type comes from the cnmt, never the file name. |
| NSZ / XCZ (compressed) | Sphaira, DBI, Awoo: install directly ([S1][S5][S6]); nsz is the reference tool ([S8]) | Streaming NCZ reader and `package-verify` proven on a real NSZ and XCZ; the planner refuses compressed packages | Wire `NczReader` into the install copy: **P0** | Needs decoded sizes for space and the content database. |
| Install to NAND and SD | Sphaira/DBI/Tinfoil: both (a fork note mentions a NAND option) ([S5][S7]) | Both, hardware-proven | GUI: **P0** | SD path writes the SD seed-encrypted files from the PC. |
| Move between NAND and SD | Console: Data Management > Move ([S10]); DBI/Sphaira: **(unverified)** | Not built | **P0** | Copy content to the other storage, rewrite the record's storage id, delete the source; all steps are existing pieces. |
| Uninstall a title, update or DLC | Sphaira: per-meta delete then rebuilds the record (source read earlier in this session); DBI: delete, orphan cleanup **(unverified)** | `uninstall`: DLC, update, whole game, cascade; NAND and SD base confirmed on console, replayed against four lab captures | GUI: **P0**; SD add-on/update removal still unconfirmed: **P1** | Tickets are kept by default, like the console. |
| Orphan and stale content cleanup | DBI: "cleanup orphaned files" **(unverified)**; console: none | `installed-titles` reports records missing from the content database and content meta nobody references; `sd-ls` lists SD NCAs; no cleanup action | Cleanup tool: **P1** | See premium ideas: content without records, records without content, empty hash folders, placeholders. |
| Ticket management | DBI: browse and delete tickets **(unverified)**; Goldleaf and Tinfoil: ticket tools **(unverified)** ([S7]) | Tickets listed by `installed-titles` (slot, key type); install normalizes and reuses slots; removal only via `uninstall --keep-tickets false` (unverified on console) | List, import, remove UI: **P1** | Keep default "never remove tickets". |
| Title list with icons, names, publisher, display version, size, storage | Sphaira games menu loads control data in a thread ([S3]); Ryujinx list shows version, id, size ([S11]) | Ids, kind, version, storage, content ids and sizes, ticket slot; no names, icons or publisher | **P0** | Control NCA RomFS holds `control.nacp` and the icon; `extract_romfs` already reads RomFS. |
| Update and DLC detection against available packages | Sphaira: update and DLC checker in the game content menu ([S3]); Switch-Library-Manager: missing updates and DLC from titledb ([S4]); Ownfoil: sections for new, DLC, updates ([S9]) | `install-plan` compares one package with the card; no library scan, no "what is missing" view | Library index and diff: **P0** | Use cnmt data from the packages, with an optional online version source as a second opinion. |
| Install many files as a queue | Sphaira/DBI: multi-select, whole folders over MTP ([S2][S5]) | `install --package` repeated, one run; no persistent queue, resume or per-item status | **P0** | One heavy job at a time; resumable after a crash. |
| Verify / integrity check | Awoo fork: NCA header signature check before install ([S6]); nsz and NSCB verify hashes ([S8]) | Package hash check against content ids; export re-hashes every NCA; `sd-ls --verify`; no "verify all installed" | Verify-installed command and UI: **P1** | Byte-exact is our strength; expose it. |
| Export to NSP, XCI, NSZ | Sphaira: export from the games menu (source read earlier); NSCB converts ([S8]) | `nsp-export` NAND and SD, byte-identical to originals | XCI and NSZ output: **P2** | NSP export is enough for most. |
| Game-card dump / install from card | Sphaira: gamecard install menu ([S1]) | none | **P2** | Needs the console; out of scope for a PC tool. |
| Save data backup and restore | DBI: browse and delete saves ([S5]); Sphaira data management menu 1.0.7 ([S1]) | CLI `backup` covers SD config and save folders; no emuMMC save extract/restore | Separate feature area: **P2** | We can already read and write saves (`save-*`); do not mix with install work. |
| Firmware management | Not offered by these tools | `firmware list/check/download` and offline `firmware-install` into an emuMMC image, hardware-proven | GUI wiring of the offline update: **P0** | Our unique feature. |
| Controller-less operation from a computer | Ownfoil/NS-USBloader need the console running a client ([S6][S9]) | Everything runs on the PC against the card | none | Our advantage. |
| Batch actions, search, sort, filter | Sphaira sort and filter (homebrew tab) ([S1]); Ryujinx/Switch-Library-Manager lists ([S4][S11]) | none for games | **P0** (needed by the title list) | |
| Multi-language titles, region | Sphaira/Ryujinx show localized names | none (NACP not read) | **P1** | NACP carries all languages. |
| Favourites, tags | none of the installers; library managers have ignore lists ([S4]) | none | **P2** | Ignore/pin lists matter for auto-update (below). |
| Duplicate detection | Switch-Library-Manager: duplicates and old updates ([S4]) | Planner reuses already-registered content; no scan | **P1** | Same NCA in NAND and SD, two versions of a patch, duplicate packages in the library. |
| Free-space management, "what can I delete" | Console shows usage only ([S10]) | SD free-space check in the planner only | **P0** (SD) | See premium ideas. |
| Safety: dry runs, undo, deltas, rehearsal images | Not found in any of the tools above | `install-plan`/`uninstall-plan`, refusal rules, copy-on-write delta, undo files, label addressing, rehearsal images, replay tests against console captures | none | Our advantage. |
| MCP server | none | none | **P1** | Read-only tools first; writes behind explicit plan approval. |

## 2. Where this project is already better

- **No console needed.** Install, uninstall, firmware update and inspection all happen on the PC; no menu navigation, no USB host mode.
- **Byte-exact verification.** Every NCA is checked against its content id on install and export; exports match original NSPs byte for byte; the uninstall replays match four console captures.
- **Plans first.** `install-plan` and `uninstall-plan` show what will be added, kept, refused (personalized tickets, damaged, compressed, no space, downgrade) before anything is written.
- **Undo.** Card writes go through a delta with the old bytes saved; `apply-delta` refuses if the card changed.
- **Classification from the package.** Base, update and DLC come from the cnmt meta type and rights ids, not from file names ([S9] shows the file-name-dependent approach Tinfoil shops take).
- **SD management from the PC.** SD content is decrypted, listed, verified and written with the console's own SD seed; no installer app does this offline.
- **Multi-source library** (planned, section 3): nobody else combines several shares with cnmt-level matching against what the card actually holds.

## 3. Premium additions, ranked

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

Today raw writing is Linux only: `tools/card/apply-delta.sh` needs a block device, `sudo` (or the helper installed by `install-sudo-helpers.sh`) and Linux `lsblk`/sysfs. The CI builds Windows and macOS too, so a GUI that wants to apply installs needs an answer there.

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
