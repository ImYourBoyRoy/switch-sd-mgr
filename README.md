# Switch SD Manager (v7.0.0)

Switch SD Manager is a portable Windows, macOS, and Linux desktop application for managing Switch games and caring for a memory card, with less-used custom-firmware tools under Advanced. It plans local game installs and updates from NSP, NSZ, XCI and XCZ files, compares a game folder with card contents, and applies supported card changes through guarded, reviewable steps.

> **Safety boundary:** This tool manages files on a user-selected workspace or SD target. It does not install CFW, bypass console protections, provide copyrighted firmware or BIOS files, or certify storage authenticity. Maintain a tested backup before changing a console environment.

Created by **Roy Dawson IV** · [GitHub](https://github.com/imyourboyroy)

## What it does

- **Portable workspace:** `configs/`, `Custom_stuff/`, `SD/`, and `RCMLoader/` are resolved relative to the executable or an explicitly selected workspace. A development run or an installed app (whose own folder may be read-only) keeps the same folders in your per-user app-data folder instead (`~/.local/share/switch-sd-mgr`, `~/Library/Application Support/switch-sd-mgr`, `%APPDATA%\switch-sd-mgr`); a `configs/` folder or a settings file next to the program keeps it portable. The reviewed starter sources are built into the program, so "Use starter sources" works everywhere.
- **Release sources:** GitHub and Codeberg release metadata with approved-host HTTPS validation, bounded retries, size limits, optional SHA-256 verification, and deterministic release selection.
- **Transactional updates:** downloads and archives are staged before commit; previous files, payload output, configuration, and manifest state can be restored when an operation fails.
- **CFW utilities:** bootlogo conversion, hosts/DNS diagnostics, storage throughput plus read-back testing, versioned RetroArch BIOS hash checks, sysmodule inspection, and core-folder backup/restore.
- **Remote workflow:** the SSH/SFTP screen was retired from the app (it was an SSH client for a host that runs an SSH server, not a Switch 1 connection). The accepted Switch remote direction is a short FTP connection and file-transfer flow. That replacement is not implemented yet; game installs and updates remain local card workflows.
- **Headless automation:** the executable supports stable CLI commands and JSON output for scripts and agentic workflows.
- **Set up an empty card (2026-12-10):** an empty card (nothing on it but the operating system's own folders) shows **Set up this card** on My SD: the one review lists Atmosphere, Hekate and the starter apps, you can untick any, and the same checks, saved copies and Undo as every other card change apply. It never formats the card and never makes an emuMMC; the main card is never set up from the app. Proven on generated cards (`lab-run care-set-up --dir FOLDER --fake-sources`); not yet on a real blank card.
- **Keyboard and quick start (2026-12-09):** Ctrl+K (Command+K on a Mac) opens a box to go to any screen, choose which card the screens show or pick the colours by typing a few letters; `?` lists every shortcut, `g` then a letter goes to a screen (for example `g` `h` for Homebrew) and `/` jumps to the search box. These only move around: none of them changes a card. Screens other than My SD load on demand, and the demo engine behind the browser preview is not part of the installed app, so the app starts with less (its largest file is 245 kB). The idea and the matcher were adapted from the sibling project NXVault.
- **Game manager:** see installed games on your card and games in selected folders; find missing updates and extra content by title metadata; add, update, move or remove supported content. Card changes are previewed first, checked before apply, and verified afterwards. The app currently separates these destinations; the agreed direction is one compact Games workspace with **On your card** and **In your folders** views. The command line and MCP server use the same engine (`src-tauri/src/core/api.rs`). Console keys are found automatically but never printed or committed.

### Status of the game manager (2026-11-30)

| Area | State |
| --- | --- |
| Install (NAND and memory card), move both ways, `move-repair` of a half-done move, export-first removal, the memory-card finish step of a removal | **Proven on the real console** with a test card: games installed by this tool (Pokemon Quest base + update + DLC, Big Pharma, ASTRONEER base + update) start and move both ways; export-first removal (ASTRONEER) and the SD removal finish step (Stencil Art) worked and the console was checked afterwards. |
| Rust `delta-apply` / `delta-undo` writer | **Proven on SWITCHTEST (2026-11-28):** applied an ASTRONEER install delta and an uninstall delta; the uninstall was undone byte-for-byte. The install delta was correctly refused after the console had run the game because old bytes had changed. Undo is only available before the console changes those bytes. |
| Journaled card-file care writer | **Proven on SWITCHTEST (2026-11-29):** add, verify, replace an existing file, exact undo and refusal when recorded bytes changed. Hash/tree captures covered 404 files. Large Atmosphere/Hekate updates, theme quarantine and console boot after an update remain open. |
| Removal of add-ons or updates stored on the memory card, ticket removal, the position of a non-front menu entry after a move | Implemented and replay-tested; not confirmed on a console. |
| Windows and macOS card layer | Compiled but not run on those systems; elevation prompts still need platform proof. |
| My SD, Games and first-run screens | Built on real Tauri commands; browser audit used mocks. The native first-run flow, owner share scan, real artwork coverage, measured accessibility and complete error/empty states have not been audited. |
| Package-format coverage | Parser and install planning accept NSP, NSZ, XCI and XCZ. The real-data NSZ proof is an NSP repacked as NSZ in a rehearsal image; full real-card install proof for every format and a scan by this app of the supplied share remain open. |
| Backups of an emuMMC (the Backups screen; `games emummc-backup-plan`, `emummc-backup`, `emummc-backup-verify`, `emummc-backup-record`, `emummc-backups`; and the guards of `emummc-restore`) | **Built (2026-12-02). Proven on generated image copies in CI** (the copy, the hash, the read-back, the record, the stop, the free-space rule, every guard class) **and read-only on a real test card (see `Todos.md`); the screen has run only against the mock engine.** A backup is one image file in `~/switch-sd-backups` with a `.sha256` and a record (`.manifest.json`) that ties it to the card and the console code (never a key). A restore compares the record with the card: the same card and console goes on as before; another card, another console or no record needs the card's name typed and one more tick; a card with no emuMMC, another size or another kind is refused (making a partition is a separate job that can erase data and is not done). Details: `docs/DESIGN_SD_CARE.md` section 38. |

Open items are listed honestly in [Todos.md](Todos.md).

## Important operational notes

1. **Firmware download behavior:** the firmware command intentionally removes the existing `SD/firmware/` contents before extracting the selected package. The wipe now happens only after the new archive has downloaded and passed validation, so a failed download or malformed zip leaves the old firmware in place. Copy the old directory elsewhere first if it must be retained.
2. Firmware packages are obtained from the configured source or the fallback community catalog; they are not Nintendo-provided downloads. The online catalog accepts only stable semantic firmware tags with ZIP assets, sorts them numerically, and ignores malformed or prerelease entries. Inspect the release and use Daybreak on the console to validate the package before installation.
3. Firmware/Atmosphere/Hekate compatibility requirements are not guessed from version-number heuristics. When a verified minimum is unavailable, the UI shows a warning and leaves final validation to the current project release notes and Daybreak.
4. The storage utility measures the active filesystem path and verifies a write/read round trip. A passing result is not a physical-card authenticity certificate.
5. The DNS utility reports `blocked`, `reachable`, `dns_failure`, or `inconclusive`; a diagnostic result is not a guarantee against account or console bans.
6. BIOS files are never bundled. The utility only hashes files already present under `SD/retroarch/cores/system/`. The bundled catalog is versioned and links to [Libretro BIOS documentation](https://docs.libretro.com/library/bios/).
7. SD restore is preview-first: the app validates archive roots, entry count, size, and duplicate paths before showing the overwrite policy. Nintendo and emuMMC data are excluded from both backup creation and restore.
11. **Updates merge your settings.** A release's `.ini` files under `config/` and `atmosphere/config/` are merged with yours: the release's file is the base (new options and documentation arrive), every setting you had switched on keeps your value, and a setting the new default no longer has is kept as a comment instead of being lost. Other files a release ships simply replace the old ones.
12. **Clean installs are scoped and backed up.** A catalog entry can list `clean_paths`, the files the package itself owns (Atmosphere's `package3`, `stratosphere.romfs`, `reboot_payload.bin`, config templates; Hekate's `bootloader/sys`). Before the new version is installed those files are copied to `<id>.bak-<timestamp>` on the card (the newest two are kept) and purged inside the install transaction, so a failure restores them. Sysmodules in `atmosphere/contents`, `atmosphere/config`, hosts, kips, patches, `automatic_backups`, `Nintendo` and `emuMMC` can never be purged. `plan` shows the purge before anything happens.
13. **Updates are guarded against silent loss** (found by rehearsing on a copy of a real card): the global blacklist never applies inside `atmosphere/` or `SaltySD/` (so `hbl.nsp`, every sysmodule's `exefs.nsp` and SaltyNX's `.elf` files install); an update that would delete a sysmodule program without replacing it, or remove more than half of a package's files, is refused; files that another installed package also tracks are never deleted; homebrew apps (`switch/**/*.nro`) a package no longer ships are kept and reported; and every file an update does remove is first saved to `<id>.bak-<timestamp>` on the card.
14. **Reading a partition-based emuMMC needs raw read access to the card.** It lives on a raw partition, not in a folder, so `nand-info --disk` and imaging need to read the device. On Linux, `sudo switch-sd-mgr helper-install` installs the read-only udev rule for you (USB disks only, re-applied on every plug; `helper-uninstall` removes it; `--no-udev-rule` skips it). Avoid adding yourself to the `disk` group: it grants write access to every disk, including your system drive. On Windows an elevated terminal is needed; on macOS use `sudo`.
8. **Config updates keep your choices.** After an Atmosphere or Hekate update the app only fills in keys that are absent or commented out, and never rewrites values you set or adds boot entries. New options that an update ships in `atmosphere/config_templates/*.ini` are merged into your file automatically and listed in the update log; entirely new sections are added only when the template ships them commented out. The Configs tab's explicit *Enforce defaults* button is the only action that overwrites values.
9. **`exosphere.ini` lives in the SD root.** Atmosphere ignores `atmosphere/exosphere.ini`; the SD Preflight flags a file left there by older builds.
10. **SD Preflight is read-only.** The SD preflight (CLI: `preflight [--path DIR]`) separates a blank card from a working CFW card and reports filesystem, free space, boot entries, leftovers, patching method, emuMMC and NAND/PRODINFO backups. It never writes to the card. It cannot prove a card is genuine, read the installed Atmosphere version, or detect archive-bit problems.

## Standalone use

### Portable desktop application

Extract the release artifact to a writable directory and launch `Switch_SD_Manager.exe` on Windows or `Switch_SD_Manager` on macOS/Linux. The app creates or uses the sibling workspace directories described above. To use a different target, choose the card at the top of the sidebar.

Do not run from a directory containing personal development configs, credentials, or build output. Release packaging reads only the reviewed public JSON allowlist in `configs/`; it never copies private `build/` or `Custom_stuff/` content.

### CLI

The compiled executable accepts an optional global workspace and JSON flag:

```text
Switch_SD_Manager [--workspace PATH] [--sd PATH] [--rcm PATH] [--json] <command> [options]
```

Examples from the extracted bundle:

```powershell
.\Switch_SD_Manager.exe doctor --json
.\Switch_SD_Manager.exe check --id atmosphere --json
.\Switch_SD_Manager.exe update --all --json
.\Switch_SD_Manager.exe sync
```

Commands:

| Command | Arguments | Behavior |
| --- | --- | --- |
| `doctor` | none | Validates workspace directories, seed files, source JSON, and manifest JSON without network or install work. |
| `clone-plan` | `--source card:LABEL\|FOLDER\|IMAGE [--to card:LABEL\|IMAGE \| --to-size BYTES] [--layout A\|B\|C] [--keep CATEGORIES] [--skip-game ID]... [--skip-folder PATH]... [--margin-percent N] [--cluster-kib N] [--keys FILE]` | Read-only plan of cloning a card to a new SD card (also `games clone-plan` and the MCP tool `clone_plan`, one JSON). Groups what is on the source into plain categories with sizes (homebrew and system files, settings, the emuMMC with its games and saves where the console keys allow, games on the memory card, saves and backups, screenshots and videos, files of the console's own storage, everything else), shows three destination layouts (`A` partition-based emuMMC plus FAT32, `B` file-based emuMMC on one FAT32 partition in parts below 4 GB, `C` FAT32 files only, which says in plain words that games' registration lives in the console storage so game files alone will not show up on another console) and whether the selection fits the destination (a card by label, an image file or `--to-size`): needed and free bytes, how much it is over by and why, what to leave out to make it fit, and a `plan_hash`. Nothing is written to any card or device; the main card may be the source and is refused as a destination, as is the source itself. Exit `1` when a destination and layout were given and it cannot be carried out. See docs/API_SURFACE.md for the JSON. |
| `games` | `<command> [flags]` (run `games --help`) | The game manager as one command per MCP tool, with the same names, flags and JSON: plan, build, apply and finish for install (`install-plan`, `install-build`), removal (`uninstall-plan`, `uninstall-build`, `uninstall-bulk-plan`, `uninstall-bulk-build` with `--export-first --export-dir`, `uninstall-finish`), moves (`move-plan`, `move-build`, `move-finish`, `move-repair-plan`, `move-repair-build`), card health and its safe fix (`card-health`, `fix-plan`, `fix-build`), the read-only clone plan (`clone-plan`), firmware (`firmware-status`, `firmware-plan`), game names, read-only (`title-names` names extra content, the card stores no names for extras: from the Game names database with `--refresh`, and from your library's file names; `installed-titles` lists every extra of every game as its own row in `parts` and always uses the Game names database when this computer has it; `names-db-status`, `names-db-update` (`--auto` is the app's own look at start), `names-db-settings` and `names-db-pictures` run the Game names database; `storage-status` lists what the app keeps on this computer with sizes, `storage-plan --item downloads` says exactly what freeing it would remove and `storage-free --item downloads --confirm <plan_hash>` removes exactly that (only the app's own cache and saved-copy folders, never a card, a key or a backup), `storage-settings` holds the retention switches, and `emummc-games` lists the games a SysNAND card's emuMMC keeps in its own storage), make this card current, one card at a time (`care-plan --card card:LABEL` plans it with the sizes, where each file comes from, the Home Menu themes switched off first and what was left out; an app kept loose in `switch/` whose newest package keeps it in a folder of its own is a **move** (`moves` in the plan: the package goes to its new place, and only the one old program file is removed, after the new files are written and read back, saved first, and only when it is proven to be the same app by the install record or by the name inside the file); `care-build --confirm <plan_hash>` downloads and proves the files on this computer; `care-apply --confirm <plan_hash>` puts them on the card through a journal with every replaced file saved first and the card re-read afterwards; `care-verify`, `care-runs` and `care-undo --confirm <undo_id>` check, list and put a run back exactly; choose what a plan does with `care-plan --only atmosphere --only hekate` (what to include) and `--leave-alone <id>` (what to leave out of this plan), the plan lists every choice with what it is required by, and `care-leave-alone --card card:LABEL --item <id>` (with `--stop` to undo it, `--dry-run` to look first) remembers "leave this one alone" in the card's own record through the same journal; the boot menu, Hekate's entries in plain words (`boot-menu-status --card card:LABEL` reads them; `boot-menu-plan --card card:LABEL --action add --template sysnand` plans one change and says what changes and what stays; `boot-menu-apply --confirm <plan_hash>` writes the menu file through the same journal and reads it back; `boot-menu-undo --confirm <undo_id>` puts it back byte for byte); the main card is refused), card care, read-only (`care-cards` classifies every attached card by what is on it; `care-status --card card:LABEL` reads the Atmosphere version from `atmosphere/package3` and judges Hekate from every one of its files (each payload copy by its own version, Nyx's own version, and the release's other files once a plan has remembered them, so Hekate is up to date only when every copy agrees and otherwise the old files are named), the firmware verdict against the newest official version, the themes, the card's install records and what is missing or out of date, using the network only with `--refresh`; `firmware-latest` shows the newest official firmware and what the latest Atmosphere and Hekate support; `firmware-fetch --confirm <version>` downloads that system update from the firmware source's stable releases (or reuses the proven copy) and proves it with four checks, on this computer only: the SHA-256 GitHub published, a complete zip, only system update files with no key file and each file matching its own name, and room on a card; `care-plan --only system_software` then plans putting it in the card's `firmware/` folder for Daybreak, through the same build, apply and undo as everything else), keys, card and first-run setup status (`keys-status`, `cards`, `helper-status`, `setup-status`, and `setup-keys-folder` for the empty private keys folder), deltas and undo (`delta-info`, `delta-verify`, `undo-files`, `apply-delta`), the library (`library-config`, `library-set-config`, `library-scan`, `library-plan`) and the game library as one row per game, read-only (`library-folders` lists the folders with their state and counts, `library-list` searches, filters, sorts and groups the games with `--query`, `--filters`, `--sort`, `--group` and compares them with a card given as `--card card:LABEL`, `library-game --application-id` shows one game part by part, `library-select --application-ids` says which packages to install), the work queue (`queue-list`, `queue-add-install`, `queue-add-uninstall`, `queue-add-move`, `queue-clear`, `queue-run`), `export-nsp`, `installed-titles`, `title-detail`, `package-inspect`, `sd-ls`, `app-update-check` and `app-update-apply`. Where a card's games live decides what is offered: `care-status` and `care-cards` carry `facts.games` (`home` is `emummc`, `sysnand` or `unknown`; `can_change`, `can_install`, and `why` in three plain parts), `facts.keys_source` (a card with its own `switch/prod.keys` is always read with those keys) and `facts.console_fingerprint` (a 64-bit code of the console the keys belong to, four groups of four hex digits, never a key). On a card whose games live in the console's own storage (`sysnand`) `installed-titles` and `card-health` read the card's own game files (sizes, updates, extras and names, no registry needed) and every command that would change a game (`uninstall-plan`, `uninstall-bulk-plan`, `move-plan`, `move-repair-plan`, `fix-plan`, `library-plan` and their builds) is refused in three plain parts. It is generated from the MCP tool list, so a tool cannot exist in one place only. Needs no workspace. The JSON goes to standard output, progress to standard error; errors are three lines (what happened, what is still safe, what to do) or, with `--json`, an `{ "error": ... }` object. Exit codes: `0` done, `1` a problem was found or it could not be done (also a plan that cannot be carried out, `card-health` with a problem), `2` wrong arguments. The main card (`SWITCH SD`) is refused by every write. Example: `games uninstall-bulk-plan --image card:SWITCHTEST --title 0100... --export-first --export-dir ~/exports`, then `games uninstall-bulk-build ... --confirm <plan_hash>`, `games apply-delta --path <delta> --confirm <delta_id>`, `games uninstall-finish ... --confirm <title id>`. See [docs/API_SURFACE.md](docs/API_SURFACE.md) for the parity matrix. |
| `self-update` | `[--check] [--yes]` | Updates this program from its GitHub releases. `--check` is read-only (prints the current and the latest version, the release notes and whether this copy can update itself; JSON with `--json`). Without it the newer version is shown and, after a yes (`--yes`, or typed), installed: the download is checked against the release's SHA-256 files (`SHA256SUMS`, `<archive>.sha256`), only the program file is replaced (configs, SD and your data are never touched) and the old one is kept aside until the next start. Nothing downloaded is ever run: start the program again to use the new version. A package-managed or read-only install is told what to do instead. Needs no workspace. |
| `preflight` | `--path DIR` (default: the SD target) | Read-only SD card check: blank vs set-up card, filesystem, free space, boot entries, leftovers, backups. Exits 1 when a problem is found. |
| `nand-info` | `--image FIRST_PART [--base-offset N]` or `--sd ROOT [--disk DEVICE]`, `--keys` | Read-only: reports the installed firmware version from a Hekate rawnand dump or an emuMMC (file-based, or partition-based via the card's block device). Needs prod.keys; keys are never printed. |
| `nand-diff` | `--before IMG --after IMG --keys FILE [--base-offset N] [--after-base-offset N] [--files-only]` | Read-only comparison of two NAND/emuMMC images: firmware before and after, changed 16 KiB blocks per partition, and the SYSTEM files that were added, removed or changed. `--after-base-offset` is for an "after" source whose emuMMC sits elsewhere (a live card), `--files-only` skips the raw partition block comparison (reads far less). For studying what a firmware install writes. |
| `cards` | `--main-label LABEL` (default `SWITCH SD`) | Read-only: lists the USB cards attached now by label and role (main card, test card, RCM loader, other), with each partition, filesystem, mount point and whether it carries an emuMMC partition. Use it instead of a remembered device letter; letters change on every replug. |
| `overlay-check` | `PATH` (a file, or a folder such as `switch/.overlays` or an unpacked release) | Read-only: reports whether each `.ovl`/`.nro` carries the `LNY2` marker that Ultrahand uses to decide an overlay is compatible with Atmosphere 1.10+. Run it on a card to see exactly which overlays Ultrahand will flag, or on a downloaded release before choosing a source. |
| `nand-file-map` / `nand-map-diff` | `--image IMG --keys FILE [--base-offset N] [--partition SYSTEM\|USER] --out JSON`; `--before JSON --after JSON` | Read-only: a JSON map (path, size, SHA-256) of every file in an emuMMC partition, and a diff of two maps. Take one before and one after anything that changes the emuMMC to learn exactly what it wrote. |
| `nsp-export` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] --app ID [--records all\|base,update,dlc,dlc:ID] [--combine] [--allow-hash-mismatch] --out DIR` | Creates NSP files from a game installed in an emuMMC: content NCAs streamed and verified against their content ids, ticket and certificate chain from the ES saves. One NSP per record, or one combined. Read-only on the card; refuses to overwrite; owner-only output. Titles stored on the memory card are exported when its root is given with the global `--sd ROOT`. **Same content, not the same file:** every NCA is byte-identical to the library's original (checked on real games), but the NSP as a whole is not guaranteed to be: the ticket and certificate container is normalised (certificate order, the master-key field and signature of some tickets differ) and `.cnmt.xml` is absent (docs/FORMATS.md 'Exporting an installed title as an NSP'). |
| `package-verify` | `--file PKG [--keys FILE]` | Read-only: streams an NSP, NSZ, XCI or XCZ (decompressing NCZ entries on the fly, nothing written) and checks every NCA against the content id in its name; with `--keys` also against the ids and sizes the meta NCAs record. Reports decoded MB/s. `nsp-inspect --verify-content` does the same after the listing. |
| `install` | `--image IMAGE_FILE\|card:LABEL --keys FILE [--base-offset 25165824] --package FILE... [--target nand\|sd --sd-root ROOT] [--reinstall] [--allow-downgrade] [--keep-required-system-version] [--apply --yes] [--delta-out FILE] [--timestamp N] [--minimal-image FILE]` | Installs NSP, NSZ, XCI and XCZ packages (compressed content streams through the NCZ reader; an XCI installs only its `secure` partition) into an emuMMC IMAGE FILE: content files hashed while streamed, tickets (normalized), required versions, version list, ns records and index, content database; consistency check before and after. Without `--apply --yes` it only plans (the same refusals as `install-plan`). Refuses cards, devices, symbolic links, read-only files and backup images. With `--delta-out FILE` it runs on a copy-on-write overlay instead: the base (an image, or a card as `card:LABEL`) is only ever opened read-only, nothing is written to it, and the changed 4 KiB pages are exported as a delta file for `delta-apply`. `--timestamp` fixes the registration time (reproducible runs); `--minimal-image` also writes a sparse image holding only the base pages the run read (a minimal rehearsal copy of the card). `--keep-required-system-version` keeps the package's firmware requirement in the database (by default it is zeroed, as on a real emuMMC). With `--target sd --sd-root ROOT` the content goes to the memory card's Nintendo folder (NAX0-encrypted, SD content database updated, records with storage id 5); the main card is refused. **Proven on the real console (2026-11-27):** games installed by this tool (Pokemon Quest base + update + DLC, Big Pharma, ASTRONEER base + update) start and can be moved both ways. |
| `uninstall` | `--image IMAGE_FILE\|card:LABEL --keys FILE [--base-offset 25165824] --title ID [--keep-tickets false] [--no-cascade] [--sd-root ROOT] [--apply --yes --unverified-ok] [--delta-out FILE] [--timestamp N] [--minimal-image FILE]` | Removes an application (with its update and DLC), an update or a DLC from an emuMMC IMAGE FILE: records and the content files nothing else uses; tickets are kept like the console does unless `--keep-tickets false`. Steps confirmed by console labs (a DLC, an update, a base-only game on console storage, a base-only game on the memory card, and the cascade as that sequence) apply directly; the rest (add-ons or updates stored on the memory card, ticket removal) are flagged unverified and need `--unverified-ok`. Same safety rules as `install`. **The command line `uninstall` is image-only:** with `--sd-root` an SD game's files are deleted in the same run on an image file, but it refuses a game on the memory card together with `--delta-out`. For a real card use `queue-add --uninstall` (build, apply, then the memory-card finish step), the GUI or the MCP server; the optional NSP export first (`export_first`) and bulk removal exist only in the GUI, MCP and the API (docs/API_SURFACE.md 'Remove: protection and bulk'). Removing a game has no undo as a feature. |
| `delta-apply` / `delta-undo` | `DELTA [--card LABEL] [--undo-out FILE] [--yes] [--dry-run]`; `UNDO_FILE [...]` | The Rust **emuMMC range writer** for the command line, app, MCP server and queue. It applies a delta (or restores its undo file) only after checking the labeled USB card, unmounted emuMMC partition, disk identity, partition table, old bytes and manifest hash; saves an owner-only undo file first and verifies read-back. Linux, Windows and macOS code exists; Linux Rust apply/undo were proven on `SWITCHTEST` on 2026-11-28. The low-level undo refuses after the console changes covered bytes. The separate `care-apply` / `care-undo` path writes ordinary card files through a journal; its add, replace, verify, exact undo and changed-byte refusal were proven on real FAT on 2026-11-29. Windows and macOS are compiled only. |
| `device-hash` | `PATH [LENGTH] [--start N] [--consistency N]` | Read-only: SHA-256 of a byte range of a file or device that fails loudly on a short or empty read; `--consistency N` (Linux) re-reads the range with direct I/O to detect unstable reads. |
| `helper-install` / `helper-uninstall` / `helper-status` / `helper-protocol` | `[--user NAME] [--no-udev-rule]`; none; none; none | The one-time passwordless card write on Linux (Windows and macOS need no setup: the operating system asks each time). Run `sudo switch-sd-mgr helper-install` once from your own account: it installs a root-owned copy of the program under `/usr/local/lib/switch-sd-mgr/`, a sudo rule (checked with `visudo` before it is activated, put back as it was if sudo's own check fails) that lets your account run exactly that copy's `elevated-apply` entry point without a password, and the read-only udev rule for USB cards. It also replaces the sudo rule of the removed shell helper and deletes that helper's root-owned scripts when it finds them; a sudo or udev file of the same name that this program did not write is never overwritten. The entry point re-checks every gate itself. `helper-uninstall` removes it all (sudo rule first); `helper-status` (no rights needed) says whether the helper is installed, current and working and prints the one command to run when something is missing. "Current" is decided by a small protocol number: the installed copy reports it (and the exact entry points it offers) through `helper-protocol`, and the program compares it with what it needs, so a rebuild of the program never makes the helper "old". It says "needs a one-time refresh" (with the reason) only when the helper speaks an older protocol than the program needs, lacks an entry point, or cannot say (a copy installed before protocol numbers existed is such a case: run `sudo switch-sd-mgr helper-install` once more); a helper in that state is never asked to write a card. |
| `image-copy` | `SOURCE COPY` | Copies an emuMMC image to a new file (never overwrites, owner-only, zero runs left sparse, free space checked first) and proves the copy identical by hashing both; a `SOURCE.sha256` file, if present, is the expected hash. The source is only read. |
| `image-verify` | `IMAGE --card LABEL` | Read-only: compares an emuMMC image with the emuMMC partition of the attached card with that label, byte for byte (SHA-256). Exit code 1 when they differ. |
| `delta-info` | `FILE` | Read-only: summarises a delta file built with `--delta-out`: kind (install or undo), the card it was built for (label, size, disk signature, emuMMC offset), number of ranges and bytes, and ranges and bytes per partition (SYSTEM, USER, ...). |
| `delta-verify` | `FILE --image IMG\|card:LABEL` | Read-only: checks that the card (or image) is the one the delta was built for and that every range still holds the exact old bytes (ready to apply) or the new bytes (already applied). Exit code 1 when neither. |
| `library-scan` | `--keys FILE [--root DIR]... [--config JSON] [--index JSON] [--rescan] [--limit N] [--save-config]` | Indexes one or more package sources (folders, mounted shares; `configs/library.json` or `--root`) by headers only, deciding base/update/DLC and the application from each package's content meta, never from its file name. Cached by (path, size, mtime), resumable. Writes only the index (and the configuration with `--save-config`). See `docs/LIBRARY.md`. |
| `library-plan` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] [--sd ROOT] [--config JSON] [--root DIR]... [--index JSON] [--only APP,..] [--exclude APP,..] [--pin APP=VERSION] [--include-dlc] [--include-installs] [--no-updates] [--storage nand\|sd\|auto] [--no-deep]` | Read-only: compares the library index with an emuMMC and lists install / update / add-DLC actions (with the install-plan verdict, storage, byte cost and whether it fits), orphans, installed games with no package and outdated records, plus an ordered install queue. |
| `install-plan` | `--image IMG\|card:LABEL --keys FILE [--package FILE]... [--root DIR]... [--target nand\|sd] [--reinstall] [--allow-downgrade] [--limit N]` | Read-only: plans the offline install of packages into an emuMMC. For each package: which titles would be added, upgraded or skipped, the content to copy (content another title already registers is not copied twice), tickets, and the refusals (damaged or compressed package, personalized or unknown tickets, missing keys or content, a system title, already installed, not newer, no space, no ticket slot) plus warnings (base game missing, firmware too old). Writes nothing. |
| `uninstall-plan` | `--image IMG\|card:LABEL --keys FILE --title ID [--keep-tickets false] [--no-cascade]` | Read-only: what removing a game, update or DLC would touch: records, tickets, content to delete and content kept because another title still uses it. Steps not yet confirmed by an uninstall lab are marked unverified. Writes nothing. |
| `card-health` | `--image IMG\|card:LABEL --keys FILE [--sd CARD_ROOT] [--verify N \| --verify-all] [--library-index FILE] [--fix [--delta-out FILE]]` | Read-only health check in plain language (what happened, what is still safe, what to do): games with missing files, leftover files nothing uses, damaged files (optional hashing), empty folders, copies on both storages, missing archive markers, unfinished installs, games that live on another card, impossible recorded sizes, free space, and a **game move left half done** (with a plan to put it back or finish it; apply it with `move-repair`). Also a space map per game and a "what can I free" advisor ranked safe / low / careful. `--fix` lists the SAFE clean-ups and, with `--delta-out`, builds them as a delta (never applied); the GUI and MCP have the same flow as plan / build / apply (`fix_plan`, `fix_build`, then `apply_delta`). |
| `move-plan` | `--image IMG\|card:LABEL --keys FILE --title ID --to nand\|sd [--sd CARD_ROOT]` | Read-only plan of moving a game between console storage and the memory card, per record: copy, destination content list, storage flip, source delete, source content list, header field, menu flag. Each step is one the console performs itself (docs/FORMATS.md, lab round 7). Refuses a game that is already there, one with a part stored somewhere else, and a destination without room (the card also needs each file's encryption header). |
| `move` | `--image IMG\|card:LABEL --keys FILE --title ID --to nand\|sd [--sd-root CARD_ROOT] [--apply --yes] [--delta-out FILE] [--timestamp N] [--minimal-image FILE] [--fast]` | Moves a game (base, update and extra content) between console storage and the memory card exactly like the console: every file is copied with the destination's encryption (hashed against its content id, read back unless `--fast`), the destination's content list gets the entry, the record flips, the source files and entry are removed, the record's update field is cleared and the menu entry marked finished. Without `--apply --yes` it plans and lists what is still to do. The console-storage side runs on an overlay and is written as a delta with `--delta-out` (apply it with `delta-apply`); the memory card's files and list change directly on the mounted card (`--sd-root`, found from the label for `card:LABEL`; the main card is refused). After a delta that moves a game TO the console storage, run the same command again without `--delta-out`: it deletes the game's files from the card once they are verified on the console storage. Safe to run again after any interruption; files are only deleted after a verified copy exists. |
| `move-repair` | `--image IMG\|card:LABEL --keys FILE --title ID --choice keep-on-console\|finish-move-to-card\|keep-on-card\|finish-move-to-console [--sd-root CARD_ROOT] [--apply --yes] [--delta-out FILE] [--timestamp N] [--minimal-image FILE] [--fast]` | Gets a game out of a move that was left half done (found by `card-health`) by naming where it should end up: for a game the console records on its own storage with copies left on the card, `keep-on-console` deletes the extra copy and `finish-move-to-card` completes the move; for the opposite state `keep-on-card` and `finish-move-to-console`. `card-health` cannot tell which way a stopped move was heading, so it lists both choices for each game and you pick. The same engine and guarantees as `move`: files are deleted only after a verified copy exists on the storage that stays; refuses when some file of the game exists on neither storage. The older `--direction forward\|back` words are still accepted (`forward` is the first choice listed, `back` the second). The Tauri commands `cmd_games_move_repair_plan` / `cmd_games_move_repair_build` and the MCP tools `move_repair_plan` / `move_repair_build` offer the same choices (no screen yet). **Proven on the real card (2026-11-27)** with the former `forward` / `back` words: a move whose delta was never applied was flagged by `card-health` and finished with `move-repair`; the plain choice names themselves are replay- and unit-tested, not yet used in a lab. |
| `repair-content-folders` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] --delta-out FILE` | Rewrites the content folders of the console storage the way the console writes them (no long-name entries, archive-bit part files). Needed for games installed by earlier versions of the installer, which the console could not move or delete cleanly (docs/FORMATS.md, 'Root cause of the remaining Quest move failures'). Builds a delta only; the card is never written here: apply it with `delta-apply`. |
| `fat-dump` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] [--partition SYSTEM\|USER] --path DIR` | Read-only diagnostic: lists a directory of a BIS-encrypted FAT partition with every raw directory entry field (short name, attributes, case flags, timestamps, first cluster, size, long-name entries), to compare how two tools wrote the same kind of entry. |
| `queue-add` / `queue-list` / `queue-run` / `queue-clear` | `queue-add --image IMG\|card:LABEL --keys FILE [--sd-root ROOT] (--package FILE... \| --uninstall TITLE...) [--to-sd] [--reinstall] [--allow-downgrade] [--keep-tickets false] [--no-cascade] [--unverified-ok] [--queue FILE]`; `queue-list [--queue FILE]`; `queue-run [--dry-run] [--apply --yes] [--queue FILE]`; `queue-clear [--all] [--queue FILE]` | A persistent, resumable work queue (`~/.switch-sd-mgr/queue.json`, atomic writes). Steps are ordered by the packages' own content meta (base before update before extra content; extra content removed before the update before the base), prepared in one pass per card and stopped at "ready to apply" with the delta files; safe to run again after a crash or cancel (a delta already on the card is noticed by its bytes). `--dry-run` plans only; `--apply --yes` also writes prepared deltas through the guarded card helper. A queued move or removal is built, applied and then finished on the memory card (`move_finish`, `uninstall_finish`) before it counts as done. The command line queues installs and removals; moves are queued through the Tauri command `cmd_queue_add_move`. |
| `sd-ls` | `--sd CARD_ROOT --image IMG\|card:LABEL --keys FILE [--verify N] [--decrypt-save NAME --out FILE]` | Read-only: lists what the SD side of an emuMMC holds (saves and content NCAs under `Nintendo/`) and checks each file's NAX0 encryption header against the console's SD seed (read from the NAND). `--verify N` proves the decryption: every save parses and re-encrypts byte for byte, the SD content database parses, and the N smallest NCAs are checked (header key, size, hash against the content id). `--decrypt-save` writes a plain owner-only copy of one SD save for study. |
| `installed-titles` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] [--sd CARD_ROOT] [--metadata]` | Read-only: lists every application in an emuMMC with its updates, DLC, content (NCA ids and sizes) and tickets, decoded from the console's own system saves and cross-checked (content database, version lists, tickets). Reports titles whose records are missing or inconsistent. An application the console keeps with no files (it was uninstalled, the Home screen shows it greyed out) is marked `archived` (`[ARCHIVED]` in the text) and is not a problem; with `--metadata` its name and icon come from the console's own cache. With `--sd CARD_ROOT` the titles stored on the memory card are cross-checked too (the SD content database is decrypted with the console's SD seed). With `--metadata` it also reads each game's name, publisher, display version and icon (see `title-info`); the JSON then holds `inventory` and `titles`. |
| `title-info` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] [--app ID] [--icons-out DIR]` and/or `--package FILE`... (global `--sd ROOT` for SD-stored titles) | Read-only: the name, publisher, display version, supported languages, icon and size breakdown (base, update, DLC, total) of every game in an emuMMC (NAND and SD storage) or of package files (NSP, NSZ, XCI, XCZ), read from the Control content (`control.nacp` and the icons). The newest installed update's Control supplies the metadata, as on the console. Icons are written to `--icons-out` (owner-only, named by application, version and Control content id, so an update's new artwork never reuses an old icon). Implausible content sizes are skipped with a warning. |
| `lab-capture` / `lab-diff` | `--image card:LABEL\|IMG --keys FILE --out DIR [--sd ROOT]`; `--before DIR --after DIR [--json]` | Read-only hardware-lab tools: a light snapshot of a test card (all SYSTEM saves, USER content names, the SD side, the inventory; about two minutes, no game data hashed) and a decoded comparison of two snapshots (ns records and index, version lists, tickets, content database, files). The main card is refused. |
| `lab-files-capture` / `lab-files-diff` | `--card card:LABEL\|--dir FOLDER --out FILE [--include-nintendo]`; `BEFORE AFTER [--json]` | The file-level lab tools (the product's replacement for `find \| sha256sum \| diff`): a deterministic manifest of every file (size, SHA-256) and folder of a test card or folder, sorted, console data left out and key files never read; and the comparison of two manifests (added, removed, changed with both hashes). Exit code 1 when they differ. The main card is refused. |
| `lab-fake-card` | `--out FOLDER [--behind]` | Writes a generated lab card: a Switch-card-shaped folder with a marker file, for the scenarios and fixtures that use the fake sources. Refuses a folder that is not empty and the main card's folder. |
| `lab-fixture-older` / `lab-fixture-modified` / `lab-fixture-clean` | `--card card:LABEL\|--dir FOLDER --item ID [--yes]`; `--card card:LABEL\|--dir FOLDER [--yes]` | Lab fixtures made by the product, not by hand: an app installed as an OLDER build (a few bytes changed, a record that says an older version, so the next plan says update), a file changed after its install (the engine must keep it), and `lab-fixture-clean`, which puts back exactly what the lab made and checks the card against the baseline manifest. They are care runs through the journaled writer: the main card is refused and a real card needs `--yes`. |
| `lab-run` | `SCENARIO\|all --dir FOLDER [--fake-sources] [--report FILE]`; `SCENARIO\|all --target card:LABEL --real --yes --item ID` | Runs a whole hardware lab as a scenario with every step asserted (`care-install`, `care-replace`, `care-refuse-changed`, `care-nothing-to-do`, `care-themes`, `care-set-up`, `boot-menu`, `care-firmware`, `care-interrupt`): PASS or FAIL per step in plain words on standard error, a JSON report saved. With `--dir` it runs on a generated card with fake sources (no network, no hardware: every build runs it); with `--real` on a test card with the real sources, after printing what it will write and only with `--yes`. See [docs/TESTING.md](docs/TESTING.md). |
| `nand-snapshot` / `nand-snapshot-diff` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] --out DIR`; `--before DIR --after DIR` | Read-only: records SYSTEM and USER of an emuMMC into one new owner-only folder, and diffs two such folders per partition (added, removed, changed). `--image card:LABEL` finds the attached card by its label and reads its emuMMC at the offset in its `emummc.ini`, so a changing device letter can never address the wrong card. `card:LABEL` works for every `--image` argument (`nand-info`, `nand-ls`, `nand-extract`, `nand-file-map`, `firmware-install` planning, `nand-diff`). |
| `nsp-inspect` / `package-survey` | `--file PKG [--keys FILE] [--deep]`; `--root DIR [--root DIR...] [--keys FILE] [--deep] [--limit N] [--out JSON]` | Read-only. `nsp-inspect` lists what an NSP, XCI, NSZ or XCZ contains without reading file data: files, tickets (signature type, common or personalized, rights id; the title key itself is never read), and with `--keys` each title's id, version, type (Application, Patch, AddOnContent, ...), required firmware, related base game and content records, flagging contents missing from the package. `--deep` also reads every NCA header to count those that need a title key. `package-survey` does this for every package below the folders (header reads only, a bad file is recorded and skipped) and writes per-file facts plus counts of every package shape to an owner-only JSON file. |
| `catalog-audit` | `[--file JSON] [--only ID,ID] [--no-forks] [--out JSON] [--detail OWNER/REPO,...]` | Read-only health audit of the update catalog: rates each source and alternate (ok / aging / stale / dead), flags sources with no healthy secondary, suggests active forks for stale ones. Needs network; set `GITHUB_TOKEN`. Never edits the catalog. |
| `nand-ls` | `--image IMG --keys FILE [--base-offset N] [--partition SYSTEM\|USER] --path DIR [--limit N]` | Read-only listing of a directory inside an emuMMC partition with each entry's FAT attribute byte. |
| `nand-extract` / `nand-partition` | `--image IMG --keys FILE [--base-offset N] --path FILE... --out DIR [--partition NAME]`; `--name NAME --bis-key KEY --out FILE` | Read-only: copies files out of SYSTEM or USER, or one decrypted raw partition, for analysis. |
| `nca-scan` / `nca-romfs` / `nca-decrypt` | `--dir DIR`; `--nca FILE [--out DIR]`; `--nca FILE --out DIR`, each with `--keys` | Read-only NCA tools: list installed content with program ids, list or extract a RomFS, or write decrypted sections. Content stored on an SD card carries an extra console-specific encryption layer and cannot be read this way. |
| `save-verify` / `save-ls` / `save-read` / `save-diff` / `save-replace` | `--save FILE [--keys prod.keys]`; `--save FILE`; `--save FILE --path P --out F`; `--save FILE --path P --data F --keys K --out F` | Save container (`DISF`) tools. `save-verify` checks the header hash, the signature and every integrity block; `save-ls` lists the files inside; `save-read` copies a file of any size out; `save-diff --before A --after B` compares two saves file by file and reports the changed byte ranges. Saves of version 0x50000 and multi-block tables are readable. `save-verify` now ignores the stale hashes of free blocks (`invalid_allocated`), so `ok` means the save is intact. `save-replace` (one single-block file) is kept; `save-edit` does everything else. The input is never modified. |
| `save-edit` | `--save IN --keys FILE --out OUT [--delete P] [--rmdir P] [--mkdir P] [--set PATH=FILE] [--patch PATH@OFFSET=HEX] [--timestamp N]` | Writes a NEW save after a batch of edits applied as one commit (the input is never modified, an existing `--out` is refused): create, replace or resize files of any length, patch bytes in place, create and delete files and directories, in saves of any version including 0x50000. The result is re-parsed, structure-checked and fully verified (hashes, header signature) before it is written. |
| `firmware-db` | `--dir FW --keys FILE [--compare-save FILE]` | Read-only: the content database records a firmware package implies, compared with a real database save. |
| `firmware-boot` | `--dir FW --keys FILE --image IMG [--base-offset N] --hardware mariko\|erista` | Read-only: checks the four boot partitions (BCPKG2) of an image against the firmware's boot image packages. |
| `firmware-install` | `--image IMG --dir FW --keys FILE [--base-offset N] --hardware mariko\|erista [--apply --yes [--boot-only]]` | Offline firmware install into an emuMMC image. Without `--apply` it only plans (read-only; works on a device). With `--apply --yes` it writes, but only to a regular file (use a copy), after hashing every package NCA and every NCA already installed against its own content id. `--boot-only` writes just the package1 copies in BOOT0/BOOT1. |
| `backup create` | `--out DIR`, `--include-games`, `--max-file-gib N`, `--force`, `--dry-run` | Mirrors the card's folders to a new folder with a SHA-256 manifest, then re-reads and verifies it. Skips installed games and files over the size cap and lists every skip. Refuses unsafe destinations or too little free space (3x headroom). Owner-only permissions. The raw emuMMC partition is not included. |
| `backup verify` | `DIR` | Re-hashes a backup against its manifest; exits 1 on any mismatch or missing file. |
| `firmware list` | `--limit N`, `--repo OWNER/NAME` | Stable firmware releases from the catalog with digest availability. |
| `firmware check` | `--target X.Y.Z`, `--installed X.Y.Z` or `--disk DEVICE --keys FILE` | Compares the installed firmware (read from the emuMMC) with the catalog, quotes what Atmosphere's release notes say, and rates firmware-sensitive tools (sys-patch, sys-clk, ldn_mitm, MissionControl and others) as `states_support`, `released_after_firmware` or `predates_firmware` for the target. Set `GITHUB_TOKEN` to avoid GitHub's anonymous rate limit. |
| `firmware inspect` | `[--dir FOLDER] [--keys FILE]` | Read-only: reads the firmware version out of the NCAs of an unpacked firmware folder (default `SD/firmware`, keys default to `SD/switch/prod.keys`). Exit code 1 when the version cannot be read. |
| `contents list` | none | Read-only inventory of `atmosphere/contents`: sysmodules, game mods, Home Menu theme/layout mods and unknown folders, with autostart state. |
| `contents audit` | `--target X.Y.Z` | Matches each sysmodule to the catalog and recommends `ok`, `update`, `verify`, `disable_until_verified`, `firmware_sensitive` or `unmanaged`, using the card comparison, the tool's release dates and whether its notes state support for the target firmware. Only autostart sysmodules can crash the boot. |
| `contents quarantine` / `contents restore` | `TITLE_ID... [--recommended --target X] [--all] --yes` | Reversible: renames `flags/boot2.flag` for an autostart sysmodule, or moves a Home Menu mod to `atmosphere/contents_quarantine/`. Nothing is deleted. `quarantine --recommended` switches off everything the audit flags for a first boot; `restore --all` switches it all back on. Without `--yes` only a plan is shown. Catalog entries list the `title_ids` each package ships, so an owner is recognised even when a sysmodule has no name. |
| `check` | `--id SOURCE_ID` | Scans all sources, or only the requested source, and reports install/update/error state. |
| `list` | none | Lists sources currently tracked as installed on the active local target. |
| `update` | `[SOURCE_ID...]`, `--all` | Installs requested sources or every `update_available`/`not_installed` source using the same ordered queue as the UI. |
| `sync` | none | Applies `Custom_stuff/` overrides to the active SD target. |

Global options:

- `--workspace PATH`: use an explicit portable workspace instead of executable-relative discovery.
- `--json`: emit machine-readable JSON on stdout; human messages go to stderr only for errors.
- Exit code `0`: success; `1`: operational/network/install failure (or, for `games`, a problem found); `2`: invalid invocation, missing workspace, or unknown requested source.

Update status is explicit: `update_available` means the remote release is newer, `not_installed` means no tracked files are present, `up_to_date` means versions match, `ahead_of_remote` means the local manifest is newer than the configured remote, and `error` means the source could not be resolved. `ahead_of_remote` is not included in install-update queues.

## Agentic and automation integration

The CLI is the supported integration surface for an agent, scheduled job, or MCP wrapper. Run `doctor --json` first, inspect the result, then use `check --json` and request explicit confirmation before `update` or `sync`. Keep the wrapper responsible for user approval, logging, and secret handling; do not place credentials in source JSON or `MEMORY.md`.

Example PowerShell automation sequence:

```powershell
$workspace = 'D:\SwitchWorkspace'
& .\Switch_SD_Manager.exe --workspace $workspace doctor --json
if ($LASTEXITCODE -ne 0) { throw 'Workspace doctor failed.' }
& .\Switch_SD_Manager.exe --workspace $workspace check --json | ConvertFrom-Json
```

An MCP server can expose these same commands as narrow tools (`doctor`, `check`, `update`, `sync`) while preserving the CLI exit code and JSON payload. Do not expose arbitrary filesystem or unrestricted SSH operations through a wrapper.

## MCP server

`switch-sd-mgr mcp` runs a [Model Context Protocol](https://modelcontextprotocol.io) server on stdin/stdout (JSON-RPC 2.0, one message per line, logs on stderr). It lets an AI agent inspect cards and installed games and plan installs and removals with the same code the GUI and CLI use (`core/api.rs`).

```bash
switch-sd-mgr mcp --keys ~/.switch/prod.keys --allow-root ~/Games              # read-only
switch-sd-mgr mcp --allow-write --keys ~/.switch/prod.keys --allow-root ~/Games  # also builds and applies
```

| Option | Meaning |
| --- | --- |
| `--allow-write` | Also offer every tool whose description starts with `WRITES` (the list is in `--help`, generated from the tool list): the builds and finish steps, `apply_delta`, `export_nsp`, the work queue and library settings tools, and `app_update_apply`. Without it they are neither listed nor callable. |
| `--allow-root PATH` | A folder that path arguments (packages, keys, delta and output files) may point into; repeatable. The delta folder `~/switch-sd-backups/deltas` is added when writing is enabled. A card is always named `card:LABEL`; device nodes such as `/dev/sda` are refused. |
| `--keys FILE` | `prod.keys` used when a call does not pass `keys`. |
| `--main-label LABEL` | The main card's label (default `SWITCH SD`). It is written like any card since 2026-12-03, with the same plan and undo; a clone never writes it. |

**Read-only tools:** `storage_status`, `storage_plan`, `cards`, `care_cards`, `care_status`, `care_plan`, `care_runs`, `care_verify`, `emummc_backups`, `emummc_backup_plan`, `boot_menu_status`, `boot_menu_plan`, `own_files_status`, `own_files_plan`, `own_files_save_plan`, `firmware_latest`, `icon_get`, `catalog_list`, `helper_status`, `keys_status`, `setup_status`, `library_folders`, `library_list`, `library_game`, `library_select`, `installed_titles` (names and icons included, and every extra of a game as its own row in `parts`), `title_names`, `names_db_status`, `names_db_update`, `names_db_pictures`, `emummc_games`, `title_detail`, `install_plan`, `uninstall_plan`, `uninstall_bulk_plan`, `move_plan`, `move_repair_plan`, `library_config`, `library_scan`, `library_plan`, `package_inspect`, `delta_info`, `delta_verify`, `sd_ls`, `card_health`, `fix_plan`, `clone_plan`, `firmware_status`, `firmware_plan`, `undo_files`, `queue_list`, `app_update_check`.
**Write tools (`--allow-write`):** `care_build`, `firmware_fetch` and `emummc_backup` (only this computer; a backup only reads the card), `emummc_backup_verify` and `emummc_backup_record` (only the record next to a backup image), `care_apply`, `care_undo`, `care_leave_alone`, `boot_menu_apply` and `boot_menu_undo` (a card's files through a journal; never the main card; the confirmation is the plan's `plan_hash`, for an undo the run id), `own_files_apply` and `own_files_undo` (your own themes, scripts and boot pictures through the same journal), `own_files_save` (only your own folder on this computer), `install_build`, `uninstall_build`, `uninstall_bulk_build`, `uninstall_finish`, `fix_build`, `move_build`, `move_repair_build`, `move_finish`, `apply_delta` (also applies an undo file; the undo file of a finished move or a finished removal from the memory card is refused: moving the game back is the way to undo a move), `export_nsp`, `library_set_config`, `names_db_settings` (the app's own settings file), `storage_free` (files in the app's own cache and saved-copy folders; the confirmation is the plan's `plan_hash`), `storage_settings` (the app's own settings file), `setup_keys_folder`, `queue_add_install`, `queue_add_uninstall`, `queue_add_move`, `queue_clear`, `queue_run`, `app_update_apply`. The exact argument and result shapes of the GUI commands and these tools are in [docs/API_SURFACE.md](docs/API_SURFACE.md).

A mutating call is always three steps. 1) *Plan* (`install_plan` / `uninstall_plan`) returns a `plan_hash`. 2) *Build* (`install_build` / `uninstall_build`) must pass that hash as `confirm`; it re-plans against the card as it is now and refuses when the hash differs, then writes a delta file (an SD install also writes the SD files to the mounted card). 3) *Apply* (`apply_delta`) must pass the delta's `delta_id` (from `delta_info`) as `confirm`, checks that the card still matches, and writes the card with the Rust `delta-apply` writer, elevated through the passwordless helper on Linux (set it up once with `sudo switch-sd-mgr helper-install`; `helper_status` reports how a write is authorised and the exact command) or through the operating system's own prompt otherwise (also on Windows and macOS). No tool ever reads or types a password, and nothing writes a block device itself. `export_nsp` needs the application's title id as `confirm`. Tool errors are tool results with `isError: true` and a structured `{ code, message, hint, still_safe, what_to_do }` (the three plain parts); unknown tools and malformed requests are JSON-RPC errors. Long calls send `notifications/progress` when the client passes a `progressToken`.

Claude Code: `claude mcp add switch-sd-mgr -- switch-sd-mgr mcp --keys ~/.switch/prod.keys --allow-root ~/Games`. Claude Desktop (`claude_desktop_config.json`):

```json
{ "mcpServers": { "switch-sd-mgr": { "command": "switch-sd-mgr", "args": ["mcp", "--keys", "/home/me/.switch/prod.keys", "--allow-root", "/home/me/Games"] } } }
```

The same functions back the GUI's `cmd_games_*` Tauri commands (`commands/games.rs`: plan, build and apply with `games://progress` events and `cmd_games_cancel`). The work queue is offered over MCP too (`queue_*`), and the command line has the same tools as `games <tool>`. Keys are found automatically when `--keys` is not given (the `SWITCH_SD_MGR_KEYS` variable, `keys/prod.keys`, the card, `~/.switch/prod.keys`).


## Developer setup

### Verified toolchain

This tree is currently verified with:

- Node.js `>=26` (Node 26.13.1 LTS, CI uses 26) and npm 12.
- Rust minimum `1.100` (Cargo edition `2024`); `rust-toolchain.toml` tracks the current stable channel.
- React `19.3.x`, Vite `8.4.0`, Vitest `5.1.2`, TypeScript `6.0.3` (the manifests are the reference: `package.json`, `src-tauri/Cargo.toml`, `rust-toolchain.toml`).
- Tauri `2.13.0` everywhere: the Rust crate (`tauri` 2.13.0, `tauri-build` 2.8.0, `tauri-plugin-dialog` 2.9.0, `tauri-plugin-opener` 2.7.3, `tauri-plugin-log` 2.10.2) and the npm packages (`@tauri-apps/api` and `cli` 2.13.0, `plugin-dialog` 2.9.0, `plugin-opener` 2.7.3) are on the same minors and on stable releases (no Tauri 3 alpha); see [the update audit](docs/UPDATE_AUDIT.md).
- `reqwest 0.13.5` with rustls, JSON, streaming, HTTP/2, and system-proxy support; SSH uses `ssh2 0.9.7`.

ESLint 10.16.0 is in use (the lint plugins were replaced by ones that declare ESLint 10). TypeScript 7 was evaluated (2026-12-01) but is not adopted yet: `typescript-eslint` 8.74.0 declares `typescript >=4.8.4 <6.1.0`. Re-run the compatibility evaluation before changing that major. The full update record is in [docs/UPDATE_AUDIT.md](docs/UPDATE_AUDIT.md).

### Install and run

```powershell
npm ci
npm run tauri dev
```

The frontend-only build is `npm run build`. The complete local quality gate is `npm run test`, and a pristine gate is `npm run test:full`.

### Validation commands

```powershell
npm run check
npm run lint
npm run test:frontend
npm run styles:check
cargo fmt --manifest-path .\src-tauri\Cargo.toml --all -- --check
cargo clippy --manifest-path .\src-tauri\Cargo.toml --all-targets -- -W clippy::pedantic -D warnings
cargo test --manifest-path .\src-tauri\Cargo.toml --all-targets
npm run security
```

`cargo audit` currently exits successfully but reports upstream GTK3/GLib and other unmaintained transitive advisories pulled by Tauri desktop dependencies. These are documented exceptions, not silently treated as a zero-advisory audit.

## Public configuration and clean-clone checks

The configuration/catalog files in [configs/](configs/README.md) are intentionally tracked.
They contain shared defaults, not credentials. Active edits must be reviewed before committing;
keep personal paths, SSH settings and secrets in a separate runtime workspace.

```powershell
node scripts/public-configs.mjs
node --test scripts/tests/*.test.mjs
```

Verified public-input summary:

```json
{"status":"ok","publicConfigs":6,"sources":48,"defaultSources":48}
```

The JSON validator is also usable by an agent or MCP wrapper as a read-only preflight.
See [the public repository audit](docs/PUBLIC_REPOSITORY_AUDIT.md) for scope and remaining gates.

## Portable release builds

The canonical assembler is `scripts/package-portable.mjs`; PowerShell, Bash, and CI all call it. It reads six reviewed public configuration files, generates an empty `configs/manifest.lock`, creates the four workspace directories, and rejects symlinks and common credential patterns. The curated catalog and restore defaults are included, not replaced by empty arrays.

```powershell
.\scripts\build.ps1 -Mode Smoke
node .\scripts\verify-portable.mjs --build-dir .\build_portable
```

```bash
chmod +x ./scripts/build.sh
./scripts/build.sh --mode smoke
```

For the Linux-only portable artifact, run `make portable-linux` on the
Remote_Build server. It uses the current lockfiles, runs lint and style checks,
builds the Linux desktop binary, assembles a unique portable folder, verifies
the packaged binary and writes a `.tar.gz` plus `.sha256` under
`build_portable/linux-<UTC timestamp>/`. This target does not run test suites or
publish a release; multi-platform release artifacts still use the reviewed
release workflow.

The smoke verifier launches the packaged executable from the OS temporary directory with `--help`, `--version`, and `doctor --json`; it also checks the extracted directory contract and forbidden private artifacts. CI generates Windows ZIP and macOS/Linux tarball artifacts from this same packaging contract. Installer bundles are disabled by design (`bundle.active: false`).

### Stable verification output

The metadata checker is deterministic:

```text
{"status":"ok","version":"7.0.0"}
```

Run it with:

```powershell
node .\scripts\check-release-metadata.mjs
```

## Project docs

| Document | What it is |
| --- | --- |
| [AGENTS.md](AGENTS.md) | Agent and contributor guide: the contract, the rules every change follows, hard safety rules, how to build, test and run hardware labs. |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | The shape of the program and an index of every tracked source file (a policy test keeps it complete). |
| [docs/PRODUCT_DESIGN.md](docs/PRODUCT_DESIGN.md) | The product contract ("kid friendly, mother approved"), principles, product map and milestones. |
| [BRAND_GUIDE.md](BRAND_GUIDE.md) | Product promise, voice, visual direction and the agreed compact Games hierarchy. |
| [docs/UX.md](docs/UX.md) | Screens, flows, exact words, glossary and error messages of the desktop app. |
| [docs/UX_AUDIT.md](docs/UX_AUDIT.md) | Preliminary UX findings, recommendations and limits of the browser audit. |
| [docs/TESTING.md](docs/TESTING.md) | Remote build workflow, validation layers and card-lab safety rules. |
| [docs/API_SURFACE.md](docs/API_SURFACE.md) | Every Tauri command and MCP tool of the game manager: arguments, results, errors, plan / build / apply / finish. |
| [docs/FORMATS.md](docs/FORMATS.md) | Formats and console behaviour learned from real hardware, with the labs that prove each claim. |
| [docs/LIBRARY.md](docs/LIBRARY.md) | The package library index and the update planner. |
| [docs/PARITY.md](docs/PARITY.md) | Feature comparison with Sphaira and other tools, gaps and premium ideas. |
| [docs/TOOLKIT_ROADMAP.md](docs/TOOLKIT_ROADMAP.md) | Capability map, safety rules, the firmware-install spike and platform verification status. |
| [docs/UPDATE_AUDIT.md](docs/UPDATE_AUDIT.md) | Toolchain and dependency freshness record. |
| [docs/PUBLIC_REPOSITORY_AUDIT.md](docs/PUBLIC_REPOSITORY_AUDIT.md) | A dated snapshot (2026-11-25) of the repository completeness review. |
| [Todos.md](Todos.md) | Open work, product decisions and lab findings. |
| [tools/README.md](tools/README.md) | The remaining developer tools in `tools/` (the card scripts are scheduled for removal). |

Rust compilation and project checks run on the remote build server. `make ci`
runs the full test suite when requested; `make portable-linux` builds and
smoke-verifies only the Linux portable artifact. See `docs/TESTING.md` and
`AGENTS.md`.

Reuse the remote project cache for ordinary changes. Cold builds are for
toolchain/lockfile changes, cache faults, configured cache thresholds, or
release acceptance. The generic-make CI task does not collect portable release
packages.

## Project layout

```text
src/                         React UI, views, hooks, and shared styles
src/views/care/, homebrew/, system/  My SD, Homebrew and Firmware (the card-care screens)
src/views/games/             Games workspace (On your card, In your folders, Add games, Update my games) and Make room, Card health, Clone to a new SD, Waiting list
src/api/                     Typed engine adapter for the screens (real Tauri commands, mock for browser dev and tests)
src-tauri/src/commands/      Tauri IPC command controllers
src-tauri/src/core/          Game engine (install, uninstall, move, queue, card health, library, MCP), paths, archive safety, downloader, transactions, SSH, backups and card care
src-tauri/src/platform/      Card layer: device enumeration, raw I/O, elevation (Linux, Windows, macOS)
docs/                        Product design, UX, API surface, formats, architecture index
BRAND_GUIDE.md               Product promise and visual direction
tools/                       Only a README: where each former shell and Python tool went (all tools are commands of the program)
keys/                        Local console keys (git-ignored, never committed)
configs/                     Public configuration, schemas and source catalogs
scripts/public-configs.mjs   Public-input allowlist and offline validation
scripts/tests/              Offline packaging regression tests
scripts/package-portable.mjs Canonical portable assembler
scripts/verify-portable.mjs  Artifact startup and structure verifier
scripts/build-linux-portable.sh Linux-only portable artifact build
.github/workflows/           CI/release workflows and their update policy
9-3-2026_tasklist.md         Audit, remediation, and acceptance checklist
MEMORY.md                    Concise project handoff and verified implementation memory
```

## Updates of the program itself

The app looks for a newer version of itself **once, a few seconds after it starts**, unless you switch that off in Settings ("Check for updates automatically", the `update_check` setting; on by default). The check is one request for the public release list of `ImYourBoyRoy/switch-sd-mgr` on GitHub: no telemetry, no account, nothing about your card or games is sent, and **nothing is downloaded or installed without your click** (Settings > Install update, or `switch-sd-manager self-update`). An update is checked against the release's SHA-256 files before it is used, replaces only the program file (never your configs, SD folder or games) and keeps the old program aside until the next start. Package-managed or read-only installs are told how to update instead. Releases publish the three portable archives with stable names, a `.sha256` for each, `SHA256SUMS`, an SBOM and a build-provenance attestation (`gh attestation verify <file> --repo ImYourBoyRoy/switch-sd-mgr`).

## Game names and pictures

A game's name and picture come from the card first: the app opens the game's own Control content with the card's own keys (its `switch/prod.keys`; each console has its own, and keys are never mixed between consoles) and reads the name, maker, version label and the 256x256 picture from it. What it reads is kept on this computer, per console, so the next look at the same card is instant (SWITCH2 as a test: 18 games named with pictures in about 10 seconds the first time, under one second after). A game whose main part needs a newer key than the key file has says so, in plain words, with the advice to dump the keys again with Lockpick_RCM.

The **Game names database** is a first-class feature (a panel on My SD, a status line in Games): a public list of game names and pictures (`blawar/titledb`'s `US.en.json`, MIT; about 26 MB to download, about 29 500 titles). The app downloads it as one file and nothing about you or your card is sent. A name the card holds always wins; the list only names games and extras the card could not name. **Get the list** / **Update the list** is one button; **Keep it up to date** is on by default (the app checks once when it starts, at most once a day: an up to date list costs one tiny conditional request and is never downloaded twice; a new list is parsed and checked before it atomically replaces the old one; offline, the copy on this computer keeps working). **Also fetch pictures for games the card cannot show** is off by default, because fetching an image tells the picture website which game you are looking at; a picture the card holds is always used first.

On the command line (the same JSON as the MCP tools and the app): `games names-db-status` (what it holds and how it stands, no network), `games names-db-update` (look now; `--auto` does what the app does at start), `games names-db-settings --keep-up-to-date on|off --fetch-pictures on|off`, `games names-db-pictures --title-ids <id> ...` (refused unless the picture switch is on), and `games emummc-games --image card:LABEL` (the games the emuMMC on a SysNAND card keeps in its own storage, read only; the Games screen lists them under "In the emuMMC on this card").

An extra (DLC) has no name on the card: the Game details panel shows every extra on its own row with its number, the end of its title id, version, size and state; an extra nobody can name shows "Extra 3 (…b003)". Extras are named, in this order, from the Game names database, then from the file names in your scanned game folders (for a package that holds exactly that extra), otherwise the stand-in. `games title-names --refresh` also looks at the list; `games installed-titles` always uses it when this computer has it.

## Security model

- Archive names are validated component-by-component; absolute paths, drive-qualified paths, traversal, and symlink entries are rejected.
- Manifest entries are logical paths relative to approved SD/Boot Bin roots and are revalidated before file operations.
- Downloads use HTTPS, an approved-host policy, bounded retries/timeouts, size limits, temporary files, and safe replacement. Hashes are checked when the source provides one.
- Configuration and manifest writes use atomic replacement; update installs use staging and rollback snapshots.
- SSH rejects host-key changes and remote traversal by default. `allow_unrestricted_remote_paths` is an explicit advanced setting and should remain off for normal SD management.
- Tauri CSP blocks object and form injection, limits scripts to the application, and removes broad Tauri filesystem permissions. Stylesheet elements are application-only; a narrowly scoped `style-src-attr 'unsafe-inline'` exception remains until the remaining React dynamic style attributes are migrated.

## License

MIT. See [LICENSE](LICENSE).
