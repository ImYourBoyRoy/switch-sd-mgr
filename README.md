# Switch SD Manager (v7.0.0)

Switch SD Manager is a portable Windows, macOS, and Linux desktop application for maintaining a Nintendo Switch custom-firmware workspace. It manages Atmosphere/Hekate and homebrew release sources, stages updates safely, mirrors payloads, validates configuration, transfers files over SSH, and provides CFW-focused diagnostics.

> **Safety boundary:** This tool manages files on a user-selected workspace or SD target. It does not install CFW, bypass console protections, provide copyrighted firmware or BIOS files, or certify storage authenticity. Maintain a tested backup before changing a console environment.

Created by **Roy Dawson IV** · [GitHub](https://github.com/imyourboyroy)

## What it does

- **Portable workspace:** `configs/`, `Custom_stuff/`, `SD/`, and `RCMLoader/` are resolved relative to the executable or an explicitly selected workspace.
- **Release sources:** GitHub and Codeberg release metadata with approved-host HTTPS validation, bounded retries, size limits, optional SHA-256 verification, and deterministic release selection.
- **Transactional updates:** downloads and archives are staged before commit; previous files, payload output, configuration, and manifest state can be restored when an operation fails.
- **CFW utilities:** bootlogo conversion, hosts/DNS diagnostics, storage throughput plus read-back testing, versioned RetroArch BIOS hash checks, sysmodule inspection, and core-folder backup/restore.
- **Remote workflow:** SSH transfers use known-hosts verification by default, timeouts, remote-root confinement, and an explicit advanced option for unrestricted roots.
- **Headless automation:** the executable supports stable CLI commands and JSON output for scripts and agentic workflows.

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
14. **Reading a partition-based emuMMC needs raw read access to the card.** It lives on a raw partition, not in a folder, so `nand-info --disk` and imaging need to read the device. On Linux, install `tools/card/99-switch-sd-mgr-read.rules` (read-only, USB disks only, re-applied on every plug; the file lists the install and removal commands). Avoid adding yourself to the `disk` group: it grants write access to every disk, including your system drive. On Windows an elevated terminal is needed; on macOS use `sudo`.
8. **Config updates keep your choices.** After an Atmosphere or Hekate update the app only fills in keys that are absent or commented out, and never rewrites values you set or adds boot entries. New options that an update ships in `atmosphere/config_templates/*.ini` are merged into your file automatically and listed in the update log; entirely new sections are added only when the template ships them commented out. The Configs tab's explicit *Enforce defaults* button is the only action that overwrites values.
9. **`exosphere.ini` lives in the SD root.** Atmosphere ignores `atmosphere/exosphere.ini`; the SD Preflight flags a file left there by older builds.
10. **SD Preflight is read-only.** Utilities > SD Preflight (CLI: `preflight [--path DIR]`) separates a blank card from a working CFW card and reports filesystem, free space, boot entries, leftovers, patching method, emuMMC and NAND/PRODINFO backups. It never writes to the card. It cannot prove a card is genuine, read the installed Atmosphere version, or detect archive-bit problems.

## Standalone use

### Portable desktop application

Extract the release artifact to a writable directory and launch `Switch_SD_Manager.exe` on Windows or `Switch_SD_Manager` on macOS/Linux. The app creates or uses the sibling workspace directories described above. To use a different target, choose it in the Dashboard or Settings view.

Do not run from a directory containing personal development configs, credentials, or build output. Release packaging reads only the reviewed public JSON allowlist in `configs/`; it never copies private `build/` or `Custom_stuff/` content.

### CLI

The compiled executable accepts an optional global workspace and JSON flag:

```text
Switch_SD_Manager [--workspace PATH] [--sd PATH] [--rcm PATH] [--json] <check|update|doctor|plan|preflight|nand-info|nand-diff|backup|firmware|contents|list|sync>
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
| `preflight` | `--path DIR` (default: the SD target) | Read-only SD card check: blank vs set-up card, filesystem, free space, boot entries, leftovers, backups. Exits 1 when a problem is found. |
| `nand-info` | `--image FIRST_PART [--base-offset N]` or `--sd ROOT [--disk DEVICE]`, `--keys` | Read-only: reports the installed firmware version from a Hekate rawnand dump or an emuMMC (file-based, or partition-based via the card's block device). Needs prod.keys; keys are never printed. |
| `nand-diff` | `--before IMG --after IMG --keys FILE [--base-offset N]` | Read-only comparison of two NAND/emuMMC images: firmware before and after, changed 16 KiB blocks per partition, and the SYSTEM files that were added, removed or changed. For studying what a firmware install writes. |
| `cards` | `--main-label LABEL` (default `SWITCH SD`) | Read-only: lists the USB cards attached now by label and role (main card, test card, RCM loader, other), with each partition, filesystem, mount point and whether it carries an emuMMC partition. Use it instead of a remembered device letter; letters change on every replug. |
| `overlay-check` | `PATH` (a file, or a folder such as `switch/.overlays` or an unpacked release) | Read-only: reports whether each `.ovl`/`.nro` carries the `LNY2` marker that Ultrahand uses to decide an overlay is compatible with Atmosphere 1.10+. Run it on a card to see exactly which overlays Ultrahand will flag, or on a downloaded release before choosing a source. |
| `nand-file-map` / `nand-map-diff` | `--image IMG --keys FILE [--base-offset N] [--partition SYSTEM\|USER] --out JSON`; `--before JSON --after JSON` | Read-only: a JSON map (path, size, SHA-256) of every file in an emuMMC partition, and a diff of two maps. Take one before and one after anything that changes the emuMMC to learn exactly what it wrote. |
| `nsp-export` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] --app ID [--records all\|base,update,dlc,dlc:ID] [--combine] [--allow-hash-mismatch] --out DIR` | Creates NSP files from a game installed in an emuMMC (NAND storage): content NCAs streamed and verified against their content ids, ticket and certificate chain from the ES saves. One NSP per record, or one combined. Read-only on the card; refuses to overwrite; owner-only output. Verified byte-identical NCAs against the library's NSPs. SD-stored titles are refused for now. | Titles stored on the SD card are exported when the card root is given with the global `--sd ROOT`.
| `package-verify` | `--file PKG [--keys FILE]` | Read-only: streams an NSP, NSZ, XCI or XCZ (decompressing NCZ entries on the fly, nothing written) and checks every NCA against the content id in its name; with `--keys` also against the ids and sizes the meta NCAs record. Reports decoded MB/s. `nsp-inspect --verify-content` does the same after the listing. |
| `install` | `--image IMAGE_FILE\|card:LABEL --keys FILE [--base-offset 25165824] --package FILE... [--reinstall] [--allow-downgrade] [--apply --yes] [--delta-out FILE] [--timestamp N] [--minimal-image FILE]` | Installs NSP/XCI packages (plain NCAs; NAND USER storage) into an emuMMC IMAGE FILE: content files hashed while streamed, tickets (normalized), required versions, version list, ns records and index, content database; consistency check before and after. Without `--apply --yes` it only plans (the same refusals as `install-plan`). Refuses cards, devices, symbolic links, read-only files and backup images. With `--delta-out FILE` it runs on a copy-on-write overlay instead: the base (an image, or a card as `card:LABEL`) is only ever opened read-only, nothing is written to it, and the changed 4 KiB pages are exported as a delta file for `tools/card/apply-delta.sh`. `--timestamp` fixes the registration time (reproducible runs); `--minimal-image` also writes a sparse image holding only the base pages the run read (a minimal rehearsal copy of the card). | With `--target sd --sd-root ROOT` the content goes to the SD card's Nintendo folder (NAX0-encrypted, SD content database updated, records with storage id 5); the main card is refused. `uninstall --sd-root ROOT` removes SD-stored titles: their files on the card are deleted only after the console-side change is in effect: an image file is written directly and the card is cleaned in the same run; with `--delta-out` the command refuses SD games (use the app or the MCP server: `uninstall_build`, `apply_delta`, then `uninstall_finish`). Removing a game has no undo as a feature: protect it with `export_first` (NSP export, verified, before anything is removed) and bulk selection (docs/API_SURFACE.md 'Remove: protection and bulk').
| `uninstall` | `--image IMAGE_FILE\|card:LABEL --keys FILE [--base-offset 25165824] --title ID [--keep-tickets false] [--no-cascade] [--apply --yes --unverified-ok] [--delta-out FILE] [--timestamp N] [--minimal-image FILE]` | Removes an application (with its update and DLC), an update or a DLC from an emuMMC IMAGE FILE: records and the content files nothing else uses; tickets are kept like the console does unless `--keep-tickets false`. The removal steps are not yet confirmed by a console uninstall lab, so applying needs `--unverified-ok`. Same safety rules as `install`. |
| `delta-apply` / `delta-undo` | `DELTA [--card LABEL] [--undo-out FILE] [--yes] [--dry-run]`; `UNDO_FILE [...]` | **The only commands that write a card**, in Rust on Linux, Windows and macOS (no Python, no shell). Applies a delta (or restores from its undo file) to the emuMMC partition after every gate: USB disk, the delta's own card label (never the main card's), exactly one unmounted emuMMC (0xe0) partition, size, disk signature, first sector, the partition table read from the bytes, every range still holding the old bytes, and the delta's data hashing to its manifest. Writes an owner-only undo file first, writes only the listed ranges (through the partition itself, opened exclusively), reads back through a fresh reader. Asks the operating system for administrator rights through its own prompt (polkit or sudo, UAC, the macOS dialog); never a password. `--dry-run` runs every gate and reports what would be written. `--test-image FILE` applies to a regular file (tests). JSON errors carry a stable `code` (`not_usb`, `holds_main_card`, `mounted`, `card_changed`, ...). |
| `device-hash` | `PATH [LENGTH] [--start N] [--consistency N]` | Read-only: SHA-256 of a byte range of a file or device that fails loudly on a short or empty read; `--consistency N` (Linux) re-reads the range with direct I/O to detect unstable reads. |
| `delta-info` | `FILE` | Read-only: summarises a delta file built with `--delta-out`: kind (install or undo), the card it was built for (label, size, disk signature, emuMMC offset), number of ranges and bytes, and ranges and bytes per partition (SYSTEM, USER, ...). |
| `delta-verify` | `FILE --image IMG\|card:LABEL` | Read-only: checks that the card (or image) is the one the delta was built for and that every range still holds the exact old bytes (ready to apply) or the new bytes (already applied). Exit code 1 when neither. |
| `library-scan` | `--keys FILE [--root DIR]... [--config JSON] [--index JSON] [--rescan] [--limit N] [--save-config]` | Indexes one or more package sources (folders, mounted shares; `configs/library.json` or `--root`) by headers only, deciding base/update/DLC and the application from each package's content meta, never from its file name. Cached by (path, size, mtime), resumable. Writes only the index (and the configuration with `--save-config`). See `docs/LIBRARY.md`. |
| `library-plan` | `--image IMG\|card:LABEL --keys FILE [--sd ROOT] [--only APP,..] [--exclude APP,..] [--pin APP=VERSION] [--include-dlc] [--include-installs] [--no-updates] [--storage nand\|sd\|auto] [--no-deep]` | Read-only: compares the library index with an emuMMC and lists install / update / add-DLC actions (with the install-plan verdict, storage and byte cost), orphans, installed games with no package and outdated records, plus an ordered install queue. |
| `install-plan` | `--image IMG\|card:LABEL --keys FILE [--package FILE]... [--root DIR]... [--target nand\|sd] [--reinstall] [--allow-downgrade] [--limit N]` | Read-only: plans the offline install of packages into an emuMMC. For each package: which titles would be added, upgraded or skipped, the content to copy (content another title already registers is not copied twice), tickets, and the refusals (damaged or compressed package, personalized or unknown tickets, missing keys or content, a system title, already installed, not newer, no space, no ticket slot) plus warnings (base game missing, firmware too old). Writes nothing. |
| `uninstall-plan` | `--image IMG\|card:LABEL --keys FILE --title ID [--keep-tickets false] [--no-cascade]` | Read-only: what removing a game, update or DLC would touch: records, tickets, content to delete and content kept because another title still uses it. Steps not yet confirmed by an uninstall lab are marked unverified. Writes nothing. |
| `card-health` | `--image IMG\|card:LABEL --keys FILE [--sd CARD_ROOT] [--verify N \| --verify-all] [--library-index FILE] [--fix [--delta-out FILE]]` | Read-only health check in plain language (what happened, what is still safe, what to do): games with missing files, leftover files nothing uses, damaged files (optional hashing), empty folders, copies on both storages, missing archive markers, unfinished installs, games that live on another card, impossible recorded sizes, free space, and a **game move left half done** (with a plan to put it back or finish it; apply it with `move-repair`). Also a space map per game and a "what can I free" advisor ranked safe / low / careful. `--fix` lists the SAFE clean-ups and, with `--delta-out`, builds them as a delta (never applied); the GUI and MCP have the same flow as plan / build / apply (`fix_plan`, `fix_build`, then `apply_delta`). |
| `move-plan` | `--image IMG\|card:LABEL --keys FILE --title ID --to nand\|sd [--sd CARD_ROOT]` | Read-only plan of moving a game between console storage and the memory card, per record: copy, destination content list, storage flip, source delete, source content list, header field, menu flag. Each step is one the console performs itself (docs/FORMATS.md, lab round 7). Refuses a game that is already there, one with a part stored somewhere else, and a destination without room (the card also needs each file's encryption header). |
| `move` | `--image IMG\|card:LABEL --keys FILE --title ID --to nand\|sd [--sd-root CARD_ROOT] [--apply --yes] [--delta-out FILE] [--timestamp N] [--minimal-image FILE] [--fast]` | Moves a game (base, update and extra content) between console storage and the memory card exactly like the console: every file is copied with the destination's encryption (hashed against its content id, read back unless `--fast`), the destination's content list gets the entry, the record flips, the source files and entry are removed, the record's update field is cleared and the menu entry marked finished. Without `--apply --yes` it plans and lists what is still to do. The console-storage side runs on an overlay and is written as a delta with `--delta-out` (apply it with `delta-apply`); the memory card's files and list change directly on the mounted card (`--sd-root`, found from the label for `card:LABEL`; the main card is refused). After a delta that moves a game TO the console storage, run the same command again without `--delta-out`: it deletes the game's files from the card once they are verified on the console storage. Safe to run again after any interruption; files are only deleted after a verified copy exists. |
| `move-repair` | `--image IMG\|card:LABEL --keys FILE --title ID --direction forward\|back [--sd-root CARD_ROOT] [--apply --yes] [--delta-out FILE] [--fast]` | Finishes (`forward`) or undoes (`back`) a game move that was left half done (found by `card-health`): the same engine and guarantees as `move`, aimed at the storage the move was heading for or came from. Refuses when some file of the game exists on neither storage. |
| `queue-add` / `queue-list` / `queue-run` / `queue-clear` | `queue-add --image IMG\|card:LABEL --keys FILE (--package FILE... \| --uninstall TITLE...) [--to-sd] [--queue FILE]`; `queue-run [--dry-run] [--apply --yes]` | A persistent, resumable work queue (`~/.switch-sd-mgr/queue.json`, atomic writes). Steps are ordered by the packages' own content meta (base before update before extra content; extra content removed before the update before the base), prepared in one pass per card and stopped at "ready to apply" with the delta files; safe to run again after a crash or cancel (a delta already on the card is noticed by its bytes). `--dry-run` plans only; `--apply --yes` also writes prepared deltas through the guarded card helper. A queued move or removal is built, applied and then finished on the memory card (`move_finish`, `uninstall_finish`) before it counts as done. |
| `sd-ls` | `--sd CARD_ROOT --image IMG\|card:LABEL --keys FILE [--verify N] [--decrypt-save NAME --out FILE]` | Read-only: lists what the SD side of an emuMMC holds (saves and content NCAs under `Nintendo/`) and checks each file's NAX0 encryption header against the console's SD seed (read from the NAND). `--verify N` proves the decryption: every save parses and re-encrypts byte for byte, the SD content database parses, and the N smallest NCAs are checked (header key, size, hash against the content id). `--decrypt-save` writes a plain owner-only copy of one SD save for study. |
| `installed-titles` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] [--sd CARD_ROOT] [--metadata]` | Read-only: lists every application in an emuMMC with its updates, DLC, content (NCA ids and sizes) and tickets, decoded from the console's own system saves and cross-checked (content database, version lists, tickets). Reports titles whose records are missing or inconsistent. Titles stored on the SD card are listed but not yet cross-checked (that database is encrypted with the SD seed). | With `--metadata` it also reads each game's name, publisher, display version and icon (see `title-info`); the JSON then holds `inventory` and `titles`.
| `title-info` | `--image IMG\|card:LABEL --keys FILE [--base-offset N] [--app ID] [--icons-out DIR]` and/or `--package FILE`... (global `--sd ROOT` for SD-stored titles) | Read-only: the name, publisher, display version, supported languages, icon and size breakdown (base, update, DLC, total) of every game in an emuMMC (NAND and SD storage) or of package files (NSP, NSZ, XCI, XCZ), read from the Control content (`control.nacp` and the icons). The newest installed update's Control supplies the metadata, as on the console. Icons are written to `--icons-out` (owner-only, named by application, version and Control content id, so an update's new artwork never reuses an old icon). Implausible content sizes are skipped with a warning. |
| `lab-capture` / `lab-diff` | `--image card:LABEL\|IMG --keys FILE --out DIR [--sd ROOT]`; `--before DIR --after DIR [--json]` | Read-only hardware-lab tools: a light snapshot of a test card (all SYSTEM saves, USER content names, the SD side, the inventory; about two minutes, no game data hashed) and a decoded comparison of two snapshots (ns records and index, version lists, tickets, content database, files). The main card is refused. |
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
| `firmware download` | `VERSION\|latest`, `--yes` | Downloads the ZIP, verifies its SHA-256, validates the archive and replaces `SD/firmware`. Without `--yes` it only prints the plan and exits 2. |
| `contents list` | none | Read-only inventory of `atmosphere/contents`: sysmodules, game mods, Home Menu theme/layout mods and unknown folders, with autostart state. |
| `contents audit` | `--target X.Y.Z` | Matches each sysmodule to the catalog and recommends `ok`, `update`, `verify`, `disable_until_verified`, `firmware_sensitive` or `unmanaged`, using the card comparison, the tool's release dates and whether its notes state support for the target firmware. Only autostart sysmodules can crash the boot. |
| `contents quarantine` / `restore` | `TITLE_ID... [--recommended --target X] [--all] --yes` | Reversible: renames `flags/boot2.flag` for an autostart sysmodule, or moves a Home Menu mod to `atmosphere/contents_quarantine/`. Nothing is deleted. `quarantine --recommended` switches off everything the audit flags for a first boot; `restore --all` switches it all back on. Without `--yes` only a plan is shown. Catalog entries list the `title_ids` each package ships, so an owner is recognised even when a sysmodule has no name. |
| `check` | `--id SOURCE_ID` | Scans all sources, or only the requested source, and reports install/update/error state. |
| `list` | none | Lists sources currently tracked as installed on the active local target. |
| `update` | `[SOURCE_ID...]`, `--all` | Installs requested sources or every `update_available`/`not_installed` source using the same ordered queue as the UI. |
| `sync` | none | Applies `Custom_stuff/` overrides to the active SD target. |

Global options:

- `--workspace PATH`: use an explicit portable workspace instead of executable-relative discovery.
- `--json`: emit machine-readable JSON on stdout; human messages go to stderr only for errors.
- Exit code `0`: success; `1`: operational/network/install failure; `2`: invalid invocation, missing workspace, or unknown requested source.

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
| `--allow-write` | Also offer `install_build`, `uninstall_build`, `uninstall_bulk_build`, `uninstall_finish`, `fix_build`, `move_build`, `move_finish`, `apply_delta`, `export_nsp`. Without it they are neither listed nor callable. |
| `--allow-root PATH` | A folder that path arguments (packages, keys, delta and output files) may point into; repeatable. The delta folder `~/switch-sd-backups/deltas` is added when writing is enabled. A card is always named `card:LABEL`; device nodes such as `/dev/sda` are refused. |
| `--keys FILE` | `prod.keys` used when a call does not pass `keys`. |
| `--main-label LABEL` | The main card's label (default `SWITCH SD`), which is never written. |

**Read-only tools:** `cards`, `helper_status`, `keys_status`, `installed_titles` (names and icons included), `title_detail`, `install_plan`, `uninstall_plan`, `uninstall_bulk_plan`, `move_plan`, `library_scan`, `library_plan`, `package_inspect`, `delta_info`, `delta_verify`, `sd_ls`, `card_health`, `fix_plan`, `firmware_status`, `firmware_plan`, `undo_files`.
**Write tools (`--allow-write`):** `install_build`, `uninstall_build`, `uninstall_bulk_build`, `uninstall_finish`, `fix_build`, `move_build`, `move_finish`, `apply_delta` (also applies an undo file; the undo file of a finished move or a finished removal from the memory card is refused: moving the game back is the way to undo a move), `export_nsp`. The exact argument and result shapes of the GUI commands and these tools are in [docs/API_SURFACE.md](docs/API_SURFACE.md).

A mutating call is always three steps. 1) *Plan* (`install_plan` / `uninstall_plan`) returns a `plan_hash`. 2) *Build* (`install_build` / `uninstall_build`) must pass that hash as `confirm`; it re-plans against the card as it is now and refuses when the hash differs, then writes a delta file (an SD install also writes the SD files to the mounted card). 3) *Apply* (`apply_delta`) must pass the delta's `delta_id` (from `delta_info`) as `confirm`, checks that the card still matches, and writes the card only through the root-owned `switch-sd-mgr-apply-delta` helper with `sudo -n` (Linux; set it up once with `sudo bash tools/card/install-sudo-helpers.sh`). No tool ever reads or types a password, and nothing writes a block device itself. `export_nsp` needs the application's title id as `confirm`. Tool errors are tool results with `isError: true` and a structured `{ code, message, hint }`; unknown tools and malformed requests are JSON-RPC errors. Long calls send `notifications/progress` when the client passes a `progressToken`.

Claude Code: `claude mcp add switch-sd-mgr -- switch-sd-mgr mcp --keys ~/.switch/prod.keys --allow-root ~/Games`. Claude Desktop (`claude_desktop_config.json`):

```json
{ "mcpServers": { "switch-sd-mgr": { "command": "switch-sd-mgr", "args": ["mcp", "--keys", "/home/me/.switch/prod.keys", "--allow-root", "/home/me/Games"] } } }
```

The same functions back the GUI's `cmd_games_*` Tauri commands (`commands/games.rs`: plan, build and apply with `games://progress` events and `cmd_games_cancel`).


## Developer setup

### Verified toolchain

This tree is currently verified with:

- Node.js `>=24` (local validation used Node `v26.7.0`) and npm `11`.
- Rust `1.98.1`, pinned in `rust-toolchain.toml`, with Cargo edition `2024`.
- React `19.2.8`, Vite `8.2.2`, Vitest `5.0.0`, TypeScript `6.0.3`.
- Tauri CLI `2.11.4`, Tauri Rust crate `2.11.5`, Tauri dialog plugin `2.7.3`, and opener plugin `2.5.5`.
- `reqwest 0.13.4` with rustls, JSON, streaming, HTTP/2, and system-proxy support; SSH uses `ssh2 0.9.6`.

TypeScript 7 and ESLint 10 were evaluated but are intentionally not adopted yet: the current `typescript-eslint` and React plugin peer ranges reject that combination. Re-run the compatibility evaluation before changing those major versions.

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

## Project layout

```text
src/                         React UI, views, hooks, and shared styles
src/views/utilities/         Utilities service hook, dashboard, panel, and data types
src-tauri/src/commands/      Tauri IPC command controllers
src-tauri/src/core/          Paths, archive safety, downloader, transactions, SSH, backups
configs/                     Public configuration, schemas and source catalogs
scripts/public-configs.mjs   Public-input allowlist and offline validation
scripts/tests/              Offline packaging regression tests
scripts/package-portable.mjs Canonical portable assembler
scripts/verify-portable.mjs  Artifact startup and structure verifier
.github/workflows/           CI/release workflows and their update policy
9-3-2026_tasklist.md         Audit, remediation, and acceptance checklist
MEMORY.md                    Concise project handoff and verified implementation memory
```

## Security model

- Archive names are validated component-by-component; absolute paths, drive-qualified paths, traversal, and symlink entries are rejected.
- Manifest entries are logical paths relative to approved SD/Boot Bin roots and are revalidated before file operations.
- Downloads use HTTPS, an approved-host policy, bounded retries/timeouts, size limits, temporary files, and safe replacement. Hashes are checked when the source provides one.
- Configuration and manifest writes use atomic replacement; update installs use staging and rollback snapshots.
- SSH rejects host-key changes and remote traversal by default. `allow_unrestricted_remote_paths` is an explicit advanced setting and should remain off for normal SD management.
- Tauri CSP blocks object and form injection, limits scripts to the application, and removes broad Tauri filesystem permissions. Stylesheet elements are application-only; a narrowly scoped `style-src-attr 'unsafe-inline'` exception remains until the remaining React dynamic style attributes are migrated.

## License

MIT. See [LICENSE](LICENSE).
