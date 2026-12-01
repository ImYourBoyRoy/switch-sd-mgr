# Reference: where an installed game lives, and what an install touches

**Status:** an outside reference (a ChatGPT research answer the owner pasted on 2026-12-01), kept to audit what this project does and to guide what it builds next. **Not authoritative.** `docs/FORMATS.md` is: it records what was proven on real cards and consoles. Where the two disagree, FORMATS.md wins until a hardware lab says otherwise, and the disagreement becomes a lab item. Confidence stated by the source: 9 of 10 for the storage architecture, the primary database ids and the partition responsibilities; lower for the exhaustive list of secondary system-save changes across all firmware versions (that needs differential hardware testing). The source did not read this repository.

## 0. Audit of this reference against the project (2026-12-01)

**Agrees with `docs/FORMATS.md` (already proven on hardware there):** NCAs on an SD card carry an extra console-specific NAX0 layer; the SD content meta database is the NAX0-wrapped save `Nintendo/save/8000000000000124` (the only copy for SD titles) while NAND titles use `SYSTEM/save/8000000000000121` and system content uses `…120`; an SD install records the title with NCM storage id 5 and does not touch `…121`; registered NCAs live in `Contents/registered/<%08X of sha256(content id)[0]>/<id>.nca/` with the archive bit set; an install also changes the ES ticket save (`…00e1`), the ns application records, required versions and the version list in the SYSTEM saves; a game's own saves are not part of its install.

**Correction to something said in this session:** an SD install does change the NAND's SYSTEM partition (ns application records and index, ES tickets, required versions, version list) but its content meta database is the SD's `…0124`, not a record in SYSTEM's `…0121`. An internal-storage (NAND) install writes the USER partition's `Contents/registered` and the `…0121` record. "Internal" means the active NAND: for an emuMMC it is the emuMMC's own SYSTEM and USER.

**Differences or gaps to check (do not assume the reference is right):**

- Its save-id table lists `…0043`, `…00e3`, `…00e4` and does not list `…0040`, `…0045`, `…0180`, which FORMATS.md records as written by a real install. FORMATS.md is a byte-for-byte comparison against a real console; keep it, and look at `…0043`, `…00e3`, `…00e4` only to see whether a firmware version or an operation (DLC, update, delete) needs them.
- It says a normal install does not need BOOT0, BOOT1, PRODINFO, BCPKG2, SAFE or the GPT. Matches this project's write window (the card writer refuses anything outside the emuMMC partition window); a firmware update (offline emuMMC update) is a separate, explicit operation that does write BOOT0/BOOT1 and the BCPKG2 packages.
- Its operation matrix (section 11) is a ready regression checklist. Map each row to an existing lab (`docs/TESTING.md`, `lab-run` scenarios, `nsp-lab`) and list the rows with no lab: install DLC, uninstall with saves preserved, archive, repeat on file-based emuMMC, interrupted install, insufficient space, compressed NSZ/XCZ.
- Its advice to keep the NCA content-type enum and the CNMT content-type enum apart: check the Rust types do not share one enum.
- Its warning that a valid-looking install can leave the content files, NCM database, ns records, save integrity and ES state out of agreement: the proposed **content consistency auditor** overlaps the card health check; list what health does not yet check (missing content, orphaned NCAs, stale database entries, bad hashes, wrong storage references, interrupted installs, including ones this tool did not make).
- Binding each NAND backend to its own external Nintendo directory (`nintendo_path` in `emummc.ini`): a SysNAND SYSTEM database with an emuMMC's `Nintendo` folder gives wrong inventories and failed authentication. Make it a hard check in every write plan, and design file-based emuMMC support around it.
- The write-protection table in section 13 is the intended policy; compare it with `core/guard.rs`, `core/deltaapply.rs` and the care writer's windows.

## 1. Installation destinations

An install is a coordinated filesystem and database transaction, not a file copy. The original NSP or XCI is not kept as an installed package: its contents are extracted, registered and spread over several locations and system databases.

| Component | sysMMC internal | sysMMC SD | emuMMC internal | emuMMC SD |
| --- | --- | --- | --- | --- |
| Game NCAs | physical USER | SD `Nintendo` folder | emulated USER | redirected `Nintendo` folder |
| Update and DLC NCAs | same mechanism as the game | same | same | same |
| Content metadata database | physical SYSTEM | SD | emulated SYSTEM | SD |
| Application records | physical SYSTEM | physical SYSTEM | emulated SYSTEM | emulated SYSTEM |
| Tickets, when applicable | physical SYSTEM | physical SYSTEM | emulated SYSTEM | emulated SYSTEM |
| Gameplay saves | physical USER | physical USER | emulated USER | emulated USER |
| Save index | physical SYSTEM | physical SYSTEM | emulated SYSTEM | emulated SYSTEM |

The SD and NAND content databases are independent, but application-level records coordinate the installed content across both. Even an install to the SD modifies the NAND's SYSTEM partition.

## 2. Package structures

NSP is a PFS0 package (program, control, data and meta NCAs, optional ticket and certificate). XCI is a gamecard image (header, HFS0 root, secure, normal and optional update partitions). NSZ and XCZ are compressed forms that must be decompressed back to the original NCAs.

| Extension | Format | Installation behaviour |
| --- | --- | --- |
| `.nsp` | PFS0 | extract the constituent content and metadata |
| `.xci` | gamecard image / HFS0 | find the installable content inside the partitions |
| `.nsz`, `.xcz` | compressed NSP, XCI | reconstruct the original NCAs |
| `.nca`, `.ncz` | content archive, compressed | one content component; decompress first |
| `.tik`, `.cert` | ticket, certificate | entitlement data |
| `.cnmt` | content metadata | title, version, dependencies, content list |

Playing a physical cartridge is different from importing a cartridge backup into installed storage: ordinary play copies nothing.

## 3. What an install does to the NAND partitions

An ordinary install must not change BOOT0, BOOT1, PRODINFO, PRODINFOF, the six BCPKG2 partitions, SAFE or the partition table. SYSTEM is modified (records, content databases, entitlements). USER is modified only for installs to internal storage (and for saves, separately). The SD filesystem is modified for SD installs. The same logical rules hold for physical sysMMC, partition-based emuMMC and file-based emuMMC; only the physical access differs. An XCI that contains a system update changes nothing about that rule unless a separate firmware update is requested.

## 4. Installing to internal NAND

```
SYSTEM:/  Contents/{registered, placehld}   save/{8000000000000000, …0043, …00e0, …00e1, …00e2, …0120, …0121, …}   saveMeta/
USER:/    Contents/{registered, placehld}   save/<allocated save ids>   saveMeta/   Album/   temp/
```

Resolve registered content paths with the content-storage path algorithm (hash folder), never assume every NCA sits directly in `registered/`. An install to NAND changes `Contents/placehld` (temporary staging), `Contents/registered` (final NCAs), `save/` and `saveMeta/` (when a save is allocated), the FAT allocation tables and directory entries, and the free-space information. NCAs in NAND are raw NCA files: they keep their own NCA encryption but have no NAX0 wrapper (the partition itself is BIS-encrypted).

## 5. Installing to SD

```
SD:/Nintendo/Contents/{private, private1, placehld, registered/<%08X>/<32-char id>.nca/{00,01,…}}
SD:/Nintendo/save/{8000000000000000, 8000000000000124}   SD:/Nintendo/Album
SD:/emuMMC/emummc.ini, RAW1/Nintendo, SD00/{eMMC, Nintendo}
```

Which `Nintendo` folder applies depends on the active NAND and `nintendo_path`.

| Property | NAND | SD |
| --- | --- | --- |
| Content | NCA | NCA |
| NAX0 wrapper | no | yes |
| BIS partition encryption | yes | no |
| Console-specific SD encryption | no | yes |
| Large-file splitting | normally unnecessary | yes |
| Path-dependent authentication | no NAX0 layer | yes (the MAC covers the path) |
| Content metadata database | SYSTEM save `…0121` | SD save `…0124` |

An SD-installed NCA cannot just be copied into the NAND's registered directory: the NAX0 layer must be handled and the destination's metadata and application registration must follow. Copying an SD content folder to another console, or changing its relative content path, invalidates its authentication. Specs: Switchbrew "SD Filesystem" and "NAX0".

## 6. The system databases (save containers)

These are save-container filenames, not standalone files; their inner files are reached through Nintendo's save filesystem format.

| Save id | Where | Purpose (per the source; verify) |
| --- | --- | --- |
| `8000000000000000` | SYSTEM | filesystem save index |
| `8000000000000043` | SYSTEM | NS application management data |
| `80000000000000E0` | SYSTEM | ES certificate storage |
| `80000000000000E1` | SYSTEM | common ticket storage |
| `80000000000000E2` | SYSTEM | personalised ticket storage |
| `80000000000000E3` | SYSTEM | ES metadata records |
| `80000000000000E4` | SYSTEM | ES electronic-licence storage |
| `8000000000000120` | SYSTEM | firmware/system content metadata |
| `8000000000000121` | SYSTEM | USER content metadata |
| `8000000000000000` | SD `Nintendo/save` | SD save index |
| `8000000000000124` | SD `Nintendo/save` | SD content metadata |

Not every install modifies every one (an update with no new entitlement may not touch a ticket database). The NCM databases hold `meta/imkvdb.arc`: title id and version, content-meta type, the content ids, sizes and types, relations between applications, updates and DLC, and required system and application versions. A normal game must not register its NCAs in `…0120`.

NCM storage ids (not GPT or BIS partition numbers): 0 None, 1 Host, 2 GameCard, 3 BuiltInSystem, 4 BuiltInUser, 5 SdCard, 6 Any. Ordinary game operations use 4 and 5.

## 7. Content types and relationships

A game is not necessarily one title: application (base), patch (update), add-on content (DLC), data patch, each with content metadata listing its program, control, data, legal information, HTML document and meta contents.

| CNMT type | Value | | CNMT type | Value |
| --- | --- | --- | --- | --- |
| SystemProgram | 0x01 | | Application | 0x80 |
| SystemData | 0x02 | | Patch | 0x81 |
| SystemUpdate | 0x03 | | AddOnContent | 0x82 |
| BootImagePackage | 0x04 | | Delta | 0x83 |
| BootImagePackageSafe | 0x05 | | DataPatch | 0x84 |

| NCA content type | Value | Contents |
| --- | --- | --- |
| Program | 0 | executable code and resources |
| Meta | 1 | CNMT |
| Control | 2 | application properties and icons (`control.nacp`, names, publisher, display version) |
| Manual | 3 | HTML/manual |
| Data | 4 | application or add-on data |
| PublicData | 5 | public content |

The NCA header enum and the CNMT enum are different: never reuse one for both. Derive every relationship from the actual CNMT, never from file names or title-id arithmetic. A combined NSP or XCI can hold a base, an update and several DLCs; each is represented on its own.

## 8. What Horizon does during an install

Services: `fs` (filesystems, save containers, encryption), `ncm` (content storage and metadata), `ns` (application lifecycle and registration), `es` (entitlements and tickets), `nim` (download and install orchestration), `qlaunch` (HOME Menu). Conceptual transaction (not a guaranteed order; installers differ across firmware and between official and homebrew): inspect the package, validate (integrity, dependencies, entitlements, space), stage in placeholder storage, register (promote verified content), commit the metadata, reconcile the application records, verify and release temporary resources. The operations are in the Switchbrew NCM services page.

## 9. Gameplay saves

Saves are independent of installed content: a 30 GB game on the SD keeps its ordinary saves in the active NAND's USER partition (Nintendo's own Data Management FAQ says so). USER `save/` holds allocated save ids (not title ids); the save index maps application id, user id, save type and save id. Types: account, device, BCAT, cache (can be an exception to internal storage), temporary, system. Not every save exists at install time. **Uninstall, archive and delete-progress are three independent operations; never delete saves by default.**

## 10. Encryption and integrity layers

NAND content: BIS AES-XTS, FAT, then the encrypted NCA. SD content: FAT32/exFAT, NAX0, then the encrypted NCA. Save containers add their own journaling, remapping, hierarchical integrity verification and authenticated headers, so a correct edit of `imkvdb.arc` does not make the enclosing container valid. References: Switchbrew Flash Filesystem, NAX0, Savegames, NCA and Ticket.

## 11. Operation matrix (baseline for regression tests)

| Operation | USER content | SYSTEM metadata | SD content | SD metadata | Gameplay saves |
| --- | --- | --- | --- | --- | --- |
| Install to NAND | add | update | n/a | n/a | conditional |
| Install to SD | n/a | update | add | update | conditional |
| NAND to SD move | remove | update | add | update | preserve |
| SD to NAND move | add | update | remove | update | preserve |
| Update game | conditional | update | conditional | conditional | preserve |
| Install DLC | conditional | update | conditional | conditional | preserve |
| Uninstall | conditional | update | conditional | conditional | preserve |
| Archive | conditional | update | conditional | conditional | preserve |
| Backup game | read | read | read | read | optional read |
| Backup saves | n/a | read index | n/a | n/a | read |
| Restore saves | n/a | conditional | n/a | n/a | write |

Entitlements need separate handling by operation and existing rights: moving content between storages inside one NAND does not by itself need a new entitlement.

## 12. Physical NAND and the emuMMC formats

The game engine should not care which backend it runs on: physical sysMMC (Hekate USB GPP), partition emuMMC (raw SD sectors), file-based emuMMC (`eMMC/00` to `NN`), or an offline NAND image (single or split). Internal content is SYSTEM and USER; external content is the `Nintendo` directory. **Bind each NAND backend to its own external Nintendo directory.**

## 13. Verification plan

Establish a real write footprint against Horizon, not only the documentation: on a disposable emuMMC, install a small legitimately owned application with an established console-side installer and compare snapshots before and after each operation. Capture partition hashes, filesystem manifests, changed save containers, decoded database differences, content hashes, free-space changes and the resulting application inventory.

Differential test list (15): install a base game to NAND; to SD; an update; one DLC; a multi-content package; compressed NSZ; move NAND to SD; move SD to NAND; archive without deleting saves; uninstall without deleting saves; first launch; restore a gameplay save; interrupt an install; insufficient storage; repeat on file-based emuMMC.

Write-protection policy: BOOT0/BOOT1 denied; PRODINFO/PRODINFOF denied; GPT read-only; BCPKG2 read-only; SAFE read-only; SYSTEM firmware content read-only; the relevant SYSTEM databases scoped write; USER game content scoped write; USER saves a separate explicit operation; the selected `Nintendo` directory scoped write.

Primary-source warning: SciresM's 17.0.0 save-issue analysis (a gist) shows how inconsistencies in the save index and a change in Nintendo's save handling caused boot failures; treat save containers and their indexes as transactional, integrity-sensitive structures, not ordinary files.

## 14. Source code and documentation to consult

Atmosphere (NCM re-implementation, filesystem abstractions, emuMMC), libnx (NCM, NS, FS, ES interfaces), hactool and nstool (archive parsing and verification), nxdumptool (content inventory, gamecard and application backups), Goldleaf (console-side content management), NxNandManager (NAND partition management), Switchbrew (the reverse-engineered specifications). Check each licence before reusing anything: this project reads the formats and writes its own Rust.
