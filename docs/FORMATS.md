# Formats learned from real hardware

Each item was derived from a real before/after pair and checked byte for byte; the implementation is
named so the claim can be re-run.

**emuMMC (partition-based) layout.** Partition start `S`; `emummc.ini` sector = `S + 0x8000`; BOOT0 at
that sector, BOOT1 at `+0x2000`, GPP (a GPT) at `+0x4000` (`nand::emummc_gpp_offset`). GPP partitions:
PRODINFO, PRODINFOF, BCPKG2-1..6, SAFE, SYSTEM, USER. SYSTEM and USER are FAT32 under AES-XTS (BIS
key 2, 0x4000-byte blocks, big-endian tweak). BCPKG2 partitions are not encrypted.

**emuMMC (file-based) layout and how the code tells the two apart** (`core/clonescan.rs`, `core/preflight.rs`, `nand-info`).
`emuMMC/emummc.ini` has `[emummc]` with `enabled`, `sector`, `path` (the emuMMC's folder, for example `emuMMC/RAW1` or
`emuMMC/SD00`) and `nintendo_path` (the folder of the console's SD files for that emuMMC, `emuMMC/<name>/Nintendo_<id>`). A
folder holding the file `raw_based` is **partition-based** (`sector` is the start of the partition plus 0x8000, see above). A folder
holding a directory `eMMC` is **file-based**: `boot0` and `boot1` (4 MiB each) and `eMMC/00`, `01`, ... the raw NAND (the GPP) in
numbered parts, which `nand::SplitImage` reads through a `NandStore` (`core/nandstore.rs`) as BOOT0, BOOT1 and then the parts joined, with the GPP at
offset 8 MiB (the part files alone, without the boot files, read as a Hekate rawnand dump at offset 0);
`sector` is 0. Every part is below the FAT32 file limit (0xFFFFFFFF bytes). Hekate also writes a marker file `file_based` in that
folder, which `nandstore::discover` reads together with `raw_based` (the layout is decided by the ini and the markers, never by a folder name).
**Observed on a real card (2026-12-01, the section at the end of this file):** Hekate cuts the parts at 0xFE000000 bytes (the length of `00`; the reader takes the size
from `00`). **Unverified:** whether a clone of a file-based card needs anything else; the clone plan counts a file-based source's own parts and, for a card it would make, assumes parts of 0xFFFF0000
bytes (the largest multiple of 64 KiB below the limit), which changes only the number of parts. Several `emuMMC/*` folders can
exist; only the one `emummc.ini` points at is active. The clone plan sizes a partition-based emuMMC from the partition itself and
takes its NAND data as the partition less 24 MiB (16 MiB head, BOOT0, BOOT1), **confirmed on the test card (2026-12-01, read-only):** its type 0xE0 partition starts at sector 0x3a28000 and its `emummc.ini` says `sector=0x3a30000`, which is 0x8000 sectors (16 MiB) after the partition start; BOOT0 is at that sector, BOOT1 4 MiB after it and the GPP 8 MiB after it, so the GPP lies 24 MiB into the partition, exactly where a raw copy of the partition (a backup image) has it (`--base-offset 25165824`). A backup image is the whole partition, 31305236480 bytes (61143040 sectors) for that card, so a restore (`emummc_restore`) is "make this byte range equal to that file" and needs no keys.

**Space on a FAT32 card (the clone plan's model, `core/cloneplan.rs`).** Each file takes whole clusters; each folder takes the
clusters its directory entries need (32 bytes per entry plus one per 13 UTF-16 units of a long name, plus `.` and `..`); two FAT
tables of 4 bytes per cluster and a reserved area are lost; a FAT32 volume needs at least 65525 clusters (the cluster size
shrinks to keep that); the first 16 MiB hold the partition table and alignment; a partition-based emuMMC partition is a multiple of
16 MiB; an MBR disk addresses at most 2 TB. A content file over 4 GB on a source that allows it is stored the way the console does
on FAT32: a folder `<id>.nca` with the archive attribute holding chunks `00`, `01` of at most 0xFFFF0000 bytes. These are planning
numbers, not measured on a card.

**Boot partitions.** `BCPKG2-1/2` (normal) hold 0x4000 zero bytes then the boot image package's
`nx/package2`; `BCPKG2-3/4` (safe) the same with the safe package; a real install writes only that
region. BOOT0 holds the normal `nx/package1` at +0x100000 and +0x140000; BOOT1 the safe-mode one at +0x0
and +0x40000. Hekate reads package1 from the emuMMC's BOOT0 to pick keys, so a new package2 with an old
package1 fails with "pkg1/pkg2 mismatch". BOOT0's four BCT slots hold console-specific signing data that
cannot be generated offline; they are not used when booting an emuMMC (`core/bootimages.rs`).

**Content ids and NCA layout.** A content id is the first 16 bytes of the NCA's SHA-256, so a genuine NCA
hashes to its own name. Registered NCAs are directories `<id>.nca/` with the archive attribute set,
holding part `00`; the FAT library cannot set that bit, so `core/fatraw.rs` patches it. Under
`Contents/registered` the hash-split folder is `sha256(content id)[0]` printed as `%08X`. NCAs stored on
an SD card carry an extra console-specific encryption layer: their headers do not decrypt with the normal
header key and a hash-equals-name test is meaningless there.

**Content meta database** (`/save/8000000000000120` system, `…121` user, in a `DISF` save, file
`/meta/imkvdb.arc`): an `IMKV` header (magic, 0, count) then `IMEN` entries (key size, value size, key,
value). Key: title id (u64), version (u32), meta type, install type, padding. Value: u16 extended-header
size, u16 content count, u16 meta count, attributes, padding, the extended header, one 24-byte record per
content (id, 6-byte size, type, id offset; the meta NCA first), then meta infos, then extended data for
system updates. Install rule: replace every entry whose title id is in the package, keep all others, in
numeric (title, version) order (`core/ncmdb.rs`).

**Save container** (`core/savefs.rs`): header and a second copy at +0x4000 (SHA-256 of 0x3d00 bytes at
0x300; AES-CMAC with the console's `save_mac_key` over 0x100..0x300), remap, duplex (A/B copies chosen
by bitmaps; commit writes the standby copy and flips `duplex_index`), journal (virtual to physical block
map; a commit allocates the lowest free physical block and frees the old one), an IVFC tree (SHA-256 of
`HMAC(label, salt seed) || block` with the top bit of the last byte set; master hash A is current, B the
previous), then an allocation-table file system. Horizon replaces a file by creating the new entry, then
deleting the old one.

**Firmware package.** The community zips are complete (about 238 NCAs). `Contents/registered` gains the
new NCAs and loses the replaced ones; the database, BCPKG2 and BOOT0/BOOT1 package1 change; about 35 other
system saves are rewritten by Horizon at first boot and are not part of the install.

**NSP install** (implemented since: see 'Offline install and uninstall write path' below; this is the original reading of the
installers, kept as the reference for the call sequence; semantics read from the open-source installers Awoo and Goldleaf,
both GPL-3.0, so only the call sequence is recorded here and no code is copied). An NSP is a PFS0 holding
`<rights id>.tik`, `.cert`, the NCAs, a `.cnmt.nca` and a `.cnmt.xml`. An installer makes these calls, and
each one is a database write that an offline install must reproduce:

1. For every NCA: `ncm` WritePlaceHolder, then Register (placeholder to content id), so the file moves
   from `Contents/placehld` to `Contents/registered`.
2. Read the CNMT from the `.cnmt.nca`, build the install content meta (the cnmt NCA's own record first,
   then the cnmt's content records, as in the system database), then `ncmContentMetaDatabaseSet` and
   `ncmContentMetaDatabaseCommit` on the destination storage's database (user: `/save/8000000000000121`).
   Some installers rewrite the required system version here; the plain cnmt is stored otherwise.
3. `esImportTicket(tik, cert)`: ticket and certificate go into the ES databases (system saves around
   `…00e0`; layout unmapped).
4. `nsPushApplicationRecord(base title id, Installed, {meta key, storage id})`: the Home menu's application
   record. For an update the base title id is the patch id with the 0x800 bit cleared, so the patch is
   appended to the base game's record rather than creating a new one (layout unmapped).

Steps 3 and 4 are internal Horizon formats that the homebrew sources do not contain, so they are derived
from a before/after diff of a real install (`nand-file-map`, `nand-map-diff`), base game first and the
update in a second round.

**What a real NSP install wrote (lab result, base game, NAND/System memory install, emuMMC on a test card).**
Diffing file maps of SYSTEM and USER before and after, then searching the changed saves for the title's
identifiers (`scratch/nsp-lab`, `nand-file-map`, `nand-map-diff`):

- USER partition: exactly the NSP's NCAs were added, each as `Contents/registered/<%08X of sha256(id)[0]>/<id>.nca/00`
  (the usual archive-bit directory); `PRF2SAFE.RCV` also changes. No file was added to SYSTEM.
- `/save/8000000000000121` (user content meta database): one new record for the title; the title id and the
  program, control, legal and cnmt content ids all appear in it (`core/ncmdb.rs` format; `core/savefs.rs`
  can already rewrite files of this size class).
- `/save/80000000000000e1` (ES ticket store): the 704-byte `.tik` is stored whole, and the rights id also
  appears in a second table in the same save. `/save/80000000000000e0`: the certificate (a slice of the
  NSP's `.cert` matches once; the framing is not yet mapped).
- `/save/8000000000000180` and `/save/8000000000000045`: tables of 16-byte records keyed by title id
  (small counters and flags; a new record appears for the title). `/save/8000000000000040` (136 MB) and
  `/save/8000000000000041` (270 MB) also contain the title id once or twice; these are the large
  application-record / control-data stores and are the hardest part, because their files span many blocks
  and their integrity trees have several levels.
- About 25 other saves changed too; those are Horizon's routine boot-time rewrites (the same ones that
  change during a firmware update) and are not part of an install.

Open items before an offline NSP install can be written: multi-block in-place edits in `core/savefs.rs`
(the current writer replaces single-block files), the exact record layouts of `…0040`, `…0041`, `…0045`,
`…0180`, `…00e0` and `…00e1`, and a before copy of each save for round-trip tests. Plan: round 2 installs
the update with the current card as the "before" (saves already copied under `scratch/nsp-lab/saves-after`),
which gives a true logical before/after pair for every one of these saves.

**Lab round 2 (the update NSP, installed on top of the base) - logical diff with `save-diff`.** With a true
before copy of each save (the round-1 copies), only these saves changed at the file level besides Horizon's
routine rewrites:

- `…0121 /meta/imkvdb.arc` grew: one more record (the patch, type 0x81).
- `…00e1 /ticket.bin` (311 bytes in five ranges) and `/ticket_list.bin` (56 bytes in one range): the new
  ticket and its list entry. `…00e0` (certificates) did not change at all: the certificate chain was already
  present.
- `…0040` (an application-record key-value store: `/index` plus `/kvs/<title id as little-endian hex>.val`,
  one value per application): the base game's value changed length, which is the patch appended to the
  base's record (the installer sources do exactly that: the update is pushed under the base title id).
- `…0045 /req_version_db` (1 byte) and `…0180 /version_list_db` (1 MiB table, sorted, so most of it shifts
  when an entry is inserted) with a 24-byte `/version_list_header` whose 2-byte count changed.
- `…0041` is an LRU icon and control-data cache (`/cache0`, `/cache1`, `/cache2`); entries appear for a new
  title. It is regenerated on demand, so an offline install may be able to leave it alone.
- `…004b`, `…00e4` and `…0210` show no logical change between the rounds.

Reader limits found along the way and now handled: directory and file tables that span several blocks
(large saves), version 0x50000 saves whose FAT has a separate hash tree (read-only), and empty files with
no allocation chain. Writing is still limited to single-block tables on older saves.

**Overlay compatibility with Atmosphere 1.10+ (Ultrahand's "Incompatible on AMS v1.10+").** Read from
Ultrahand's open source and confirmed against a real card: an NRO is treated as compatible only when the
`MOD0` block (at the text segment's file offset plus the MOD0 offset stored at 0x4) has `LNY2` at +52 and a
non-zero version at +56. Builds made with an older libnx lack it and are flagged, whatever their version
number: two builds of "DNS-MITM Manager 0.2.0" differ (the original is flagged, sthetix's rebuild is ready),
and the catalog's pad-macro 2.0.1 is flagged while a 2.0.2 pre-release is ready. `core/ovlcheck.rs`,
`overlay-check`. Ultrahand also has a per-overlay "Force AMS110+ Support" toggle that bypasses the check;
it does not change the binary.

**Lab round 4: one game, three installs (Pokemon Quest, 233 MB base, 43 MB update, two 0.1 MB DLC).**
Snapshots (`nand-snapshot`) before and after each step, plus all 107 saves extracted after each step
(`scratch/nsp-lab/pq/`). Every step wrote only NCAs to USER (`Contents/registered/...`) and changed saves in
SYSTEM; nothing was added to SYSTEM.

| Step | USER NCAs added | Content DB `0121` imkvdb.arc | ES `00e1` | Other saves |
| --- | --- | --- | --- | --- |
| Base | 4 | grows | ticket list/ticket data change | `0040` kvs, `0041` cache, `0045`, `0180` |
| Update | 4 | 1268 -> 1424 bytes (+156) | ticket data +311 changed bytes | `0045` one byte, `0040` index and kvs, `0041` new cache entries for the title, `0180` version list rewritten |
| DLC (Expedition Pack) | 2 | 1424 -> 1524 bytes (+100) | `ticket.bin` 311 changed bytes, `ticket_list.bin` 56 | `0040` the title's kvs value grows 568 -> 592 bytes (one more 24-byte record), `0041` the title's two cached `.val` files are dropped and `lru_list.dat` rewritten, `0180` version list rewritten |

Observations: a DLC install needs a ticket (the NSP carries a `.tik`), so the ES saves are part of every DLC
install; the Home menu's cached application records (`0041` cache) are invalidated and rebuilt by the
console, so an offline installer can delete the title's cache entries instead of generating them.
Dreamlight Valley's 36 MB "base" is a stub: the playable content is the 4.9 GB update, so a base alone
shows "needs download". Still to decode from these pairs: `0040` record layout, `0045` flag, `0180`
version list entries, `ticket_list.bin` entries.

## Installed-title records (decoded from the Pokemon Quest and Cafe Mix installs)

Implemented read-only in `core/titles.rs` (`installed-titles`); every field below was confirmed by diffing real
installs and by cross-checking all 50 applications and 231 tickets of a real emuMMC.

**`8000000000000040` (ns application records).** `/kvs/<application id, little-endian bytes as hex>.val`
(for `01005d100807a000` the name is `00a00708105d0001`). A value is a fixed 0x208-byte header followed by
`count` content storage records of 0x18 bytes, so its length is `0x208 + 0x18 * count` (the reader refuses any
other length).

- Header: u32 `count` at 0; u32 unix time at 0x68 (registration; set on the first install of the application
  and unchanged by update and DLC installs); a byte at 0x72 that was 1 after the base install and 2 after the
  update (a revision counter; DLC leaves it unchanged; meaning not fully mapped); play statistics (first and
  last played, play time, launch count) appear at 0x10 to 0x48 only after the game has been started.
- Record: `title id u64`, `version u32`, `meta type u8` (0x80 application, 0x81 patch, 0x82 add-on), `install
  type u8` (0), 2 bytes padding, `storage id u8` (4 built-in user, 5 SD card), 7 bytes padding.
- Install appends a record (base, then update, then each DLC) and increments `count`; the file grows by 24
  bytes per record. `/index` (196624 bytes): u64 change counter at 0 (it rose by 8 for the update and by 8 for
  the DLC), u64 entry count at 8, then 0x18-byte entries `{ application id, flags, change counter }` starting at 0x10
  (the new application is appended; entry order is not sorted).

**`8000000000000180` (version list) and `8000000000000045` (required versions).** Both use a 24-byte
`VMDB` header: `u32 1`, `"VMDB"`, `u32 time` (version list only; updated by every install), 4 bytes, `u32
record count` at 16, `u32 capacity` at 20 (version list 0x10000, required versions 0x4000, records of 16 bytes).
Version list: records `{ application id u64, version u32, version u32 }` sorted by application id, led by a
sentinel record `{ 0, 0xdead0000, 0xdead0000 }`; an update install sets both versions of the application's
record to the update version. Required versions: `{ application id u64, version u32, 4 bytes padding }` in
install order (a new application is appended at the end with version 0; an update sets its version). Bytes of
the files beyond the records are stale garbage from earlier use and must be ignored (the first 0x4000 bytes
and later regions differ between snapshots without meaning).

**`80000000000000e1` (ES tickets).** `ticket_list.bin` is 16000 slots of 32 bytes `{ rights id (16), 16 bytes
(zero for common tickets) }` followed by an end marker slot (28 bytes of 0xff and 4 zero bytes); everything after the
marker is stale garbage. `ticket.bin` is 16000 slots of 1024 bytes and slot *n* holds the ticket of list slot *n*
(the ticket bytes from the `.tik` of the NSP, padded to 1024). Installing a title with a ticket appends to both
arrays and moves the end marker; the rights id has the title id (big-endian, of the base, update or DLC) in its
first 8 bytes and the master key revision in its last byte. Tickets seen: all RSA-2048 SHA-256 signed (type
0x10004), issuer `Root-CA00000003-XS00000020`, common key type; the 0xff signature of a fake-signed ticket is
accepted by the console. Certificates (`00e0`) did not change in any install.

**`8000000000000041` (ns application view cache).** `/cache0`, `/cache1` hold one `.val` per application and
language, `lru_list.dat` and `cache.dat` index them. An update or DLC install deletes that application's cached
`.val` files; the console rebuilds them, so an installer can delete them instead of generating them
(lru list and cache index handling is not decoded yet).

**Content storage.** Content stored on the SD card is listed in the SD card's own content database
(`Nintendo/save/8000000000000124`), which is encrypted with the console's SD seed (not decoded yet); this is
why `installed-titles` reports SD-stored titles without cross-checking their content.

**NSP, XCI and ticket layouts (verified against 530 real packages, `nsp-inspect`, `package-survey`).**

- NSP is a PFS0: magic, entry count, string table size, then 0x18-byte entries (data offset relative to the end of
  the string table, size, name offset). Real NSPs hold `<id>.nca`, `<id>.cnmt.nca`, `<rights id>.tik`,
  `<rights id>.cert` and often `<id>.cnmt.xml` (plus `.jpg`, `.nacp.xml`, `.programinfo.xml`, `.legalinfo.xml` for a
  base game). Names follow `<32 hex>.<ext>` in every sample. NSZ/XCZ replace an NCA with `<id>.ncz`; the meta NCA
  stays a normal `.cnmt.nca`, so the meta can still be read.
- XCI: `HEAD` at 0x100; the root HFS0 address is the u64 at **0x130** (0xF000 in the samples; its size is at 0x138),
  not 0x138. The root HFS0 (entries 0x40 bytes: offset, size, name offset, hashed size, reserved, hash) lists the
  partitions `update`, `normal`, `secure` and sometimes `logo`; each is an HFS0 whose entry offsets are relative to its
  own data start. Game NCAs and their meta NCAs are in `secure`; an XCI carries no tickets (its NCAs use standard
  crypto) and the `update` partition holds firmware, which an installer must ignore. A partition can hold several
  titles: Super Smash Bros. Ultimate holds 101 meta NCAs (base, update and 99 DLC).
- Ticket: u32 signature type (0x10000-0x10005; 0x10004 RSA-2048/SHA-256 is the only one seen), the signature and padding
  (the whole block is 0x140 bytes for RSA-2048), then a 0x180-byte body: issuer at 0, the 0x100-byte title key block
  at 0x40, format version 0x140, key type 0x141 (0 common, 1 personalized), master key revision 0x145, ticket id
  0x150, device id 0x158, rights id 0x160, account id 0x170. The last byte of the rights id is the master key
  generation; the byte at 0x145 disagrees with it in 158 of 510 real tickets, so use the rights id.
- CNMT extended header by type: Application (patch id u64, required system version u32, required application
  version u32), Patch (application id, required system version, extended data size), AddOnContent (application id,
  required application version), Delta (application id, extended data size). The system version packs
  major<<26 | minor<<20 | micro<<16.
- A Patch's meta lists DeltaFragment contents (type 6) that are never present in the NSP; they are not required.
- Survey result (519 NSP, 1 NSZ, 9 XCI, 1 XCZ): 530 AddOnContent, 57 Application and 52 Patch metas; every ticket is
  common key and RSA-2048/SHA-256; no personalized tickets, no other signature types; every NCA header was NCA3 and
  readable with the console's keys; 509 packages have title-key NCAs and all of those carry a ticket.

## Exporting an installed title as an NSP (`nsp-export`)

Implemented in `core/nspwrite.rs`; read-only on the card. For each record of an application on the NAND USER
partition it writes `<rights id>.cert`, `<rights id>.tik`, the content NCAs and the meta NCA as
`<id>.cnmt.nca`, in a PFS0 container. NCAs are streamed from
`Contents/registered/<%08X of sha256(content id)[0]>/<content id>.nca/00` and hashed on the way (the first
16 bytes of the SHA-256 must equal the content id; a mismatch is an error). The ticket is the first
`offset + 0x180` bytes of its 1024-byte `ticket.bin` slot (0x2C0 for RSA-2048). The certificate chain comes
from the ES certificate save `80000000000000e0` (`/certificate/CA00000003` 1024 bytes and
`/certificate/XS00000020` 768 bytes).

**PFS0 header rule (matches the library's NSPs):** `PFS0`, entry count, string table size, 0; 24-byte entries
`{ offset, size, name offset, 0 }` with files back to back (no alignment between files); the string table holds
the NUL-terminated names and is padded with zeros so that the header ends on a 16-byte boundary (header sizes
0x1d0, 0x150, 0x110 for 7, 5 and 4 entries were reproduced exactly).

**Proof (Pokemon Quest base, update, Expedition Pack; Pokemon Cafe Mix base and update; all exported from the
TESTSD emuMMC, compared by SHA-256 per file with the library's original NSPs):**

| Item | Result |
| --- | --- |
| Every content NCA and every meta NCA (21 files, up to 232 MB) | byte-identical to the originals |
| `.cnmt.xml` (and other `.xml`, `.jpg`) | not in the export: NSP builders add them; the console does not store them, and installers do not need them |
| Base and DLC certificate chains | identical |
| Update certificate chains (Quest, Cafe Mix) | same two certificates in the opposite order (the originals are XS then CA; real NSPs use either order, an importer reads the chain back to back) |
| Quest base ticket | two bytes differ at ticket offsets 0x285 and 0x286 (body 0x145/0x146): the installed copy has the master key revision at 0x145 and zero properties, the original has 0 and 4. The ES copy normalises the revision into the field the rights id agrees with |
| Quest and Cafe Mix update tickets | the original carries Nintendo's real RSA signature; the installed copy has a 0xff-filled (fake) signature; every other byte is identical |
| Cafe Mix base ticket and the DLC ticket | byte-identical |

So the ES copy of a ticket is what the installing tool left there (here DBI): exporting it gives a working
fake-signed common ticket, not the original signature. The original signature cannot be recovered from the card.

**What an installer going the other way must mirror:** the ticket is stored unmodified in `ticket.bin` slot *n*
and its rights id in `ticket_list.bin` slot *n*; the master key revision for decisions is the rights id's last
byte, not the ticket field at 0x145 (they disagree in about a third of real tickets); the certificate chain
order in a package is not significant; the stored NCA is the package NCA byte for byte (USER partition), so
installing is a verbatim copy plus the records.

**Whole-file identity:** the proof above is per file inside the package. An exported NSP has the same verified content (every
NCA checked against its content id on the way out and again when the export-first removal reads the package back) but is
**not byte-identical to the library file** in general: the ticket and certificate container is normalised (the ES copy of a
ticket, the certificate order, absent `.cnmt.xml`), so two NSPs of the same game differ in those parts. Exporting the same
installed game twice gives byte-identical NSPs (shown in 'Proofs run' below).

**Limits:** SD-stored titles are exported with `--sd ROOT` through the NAX0 reader (see 'Installing to the SD card'); on a card whose
root is not given they are refused (their NCAs carry the SD-seed encryption layer and their content
database is encrypted; see `core/sdstorage.rs`); personalized tickets, unknown signature types and
unknown certificate issuers are refused; a title without an ES ticket is exported without `.tik`/`.cert`.

## XCI, NSZ, XCZ and NCZ (compressed sources)

Implemented in `core/ncz.rs` (`NczReader`, `verify_package`) and checked by `package-verify` on real files.

**XCI needs no decompression.** An XCI is a game-card image: a `HEAD` header at 0x100, the root HFS0 offset at
0x130, and HFS0 partitions `update`, `normal`, `secure` and `logo`. The installable NCAs, tickets-free, are the
plain files of the `secure` partition (`<content id>.nca`, `.cnmt.nca`); an installer reads them straight from
their offsets. Partitions other than `secure` hold the system update and logo and are not installed as games.

**NSZ and XCZ are NSP and XCI with `.ncz` instead of `.nca`.** `.cnmt.nca` files and tickets stay as they
were. An XCZ keeps the original (uncompressed) sizes in its root partition table, so its `secure` partition
"extends past the end of the file"; the file entries inside the partition are laid out as stored and are the
ones to trust (`verify_package` ignores that partition-size complaint for compressed containers only).

**NCZ layout** (little endian; from the open source `nsz` project, nicoboss/nsz `Decompressor.py`,
`BlockDecompressorReader.py`, `Header.py`; this is an independent implementation):

| Offset | Content |
| --- | --- |
| 0x0000 | The first 0x4000 bytes of the NCA, unchanged (still encrypted with the header key). |
| 0x4000 | `NCZSECTN`, `u64 section count`, then per section 64 bytes: `u64 offset` (absolute in the NCA), `u64 size`, `u64 crypto type`, `u64 padding`, `16 bytes key`, `16 bytes counter`. |
| then | Either one zstd stream (solid), or `NCZBLOCK`: `u8 version` (2), `u8 type` (1 = zstd), `u8 unused`, `u8 block size exponent` (14 to 32), `u32 block count`, `u64 decoded size`, `u32` compressed size per block, then the blocks. |

- The decoded body is the NCA from byte 0x4000 on **decrypted**. Sections of crypto type 3 (AES-CTR) and 4
  (AES-CTR-EX) are re-encrypted with AES-128-CTR: counter block = first 8 bytes of the section counter, then the
  big-endian u64 `offset >> 4` of the position (it keeps counting through the section). Other types are
  stored as they were.
- If the first listed section starts after 0x4000, the gap is part of the body, stored unencrypted.
  Sections are contiguous; the NCA size is `0x4000 + sum of section sizes`.
- In block form every block holds `1 << exponent` decoded bytes (the last one the remainder); a block whose
  stored size equals its decoded size is stored raw, a smaller one is a zstd frame. Blocks decode
  independently, which allows random access.
- The result is bit-identical to the original NCA, so `first 16 bytes of SHA-256(NCA) == content id` (the
  file name) verifies every NCA and every decompression with no other reference. This is also how plain
  NCAs in NSP and XCI are verified.

**Is there a shortcut that avoids decompressing?** No. The installed NCA must be the original bytes (its
hash is its name, and the console reads it back), and the body of an NCZ exists only as compressed,
decrypted data, so every body byte must be decoded and re-encrypted. What is avoidable is the cost:
decoding streams (nothing is written to a temporary file and memory is the zstd window plus a 1 MiB buffer),
the blocks of NCZBLOCK files are independent, and the headers, tickets and meta NCAs (which are never
compressed) can be read without decoding anything. XCI needs no decoding at all.

**Measured on real files (`package-verify`, optimized build, library on a network share).** Every NCA matched its
content id: two plain NSPs (233 MB and 43 MB), one XCI (823 MB), the NSZ of Pokemon Legends Z-A (3.8 GB packed,
one solid NCZ of 4.3 GB decoded, 8 MB zstd window) at 13.1 MB/s and the XCZ of Demon Slayer Hinokami Chronicles 2
(12.5 GB packed, one NCZ of 13.8 GB decoded) at 13.3 MB/s; both were limited by the share, not the CPU. On a
local copy the decode plus AES-CTR plus SHA-256 pipeline used 3.6 s of CPU per 688 MB (about 190 MB/s) with
libzstd; the pure Rust `ruzstd` decoder needed 7.9 s for the same data, so the `zstd` crate (C libzstd, already
compiled for `zip`) is used. Both real NCZ files are in solid form; block form is covered by synthetic tests.


## Content database registration of a package (checked against real installs)

For an installed title the content meta database (`0121`, key = title id, version, meta type) lists the
meta NCA plus every content of the package except delta fragments: a patch package that lists five
`DeltaFragment` contents it does not ship (Pokemon Cafe Mix update) registers only its meta NCA and the
non-delta content (five NCAs). Checked on all six NAND-installed titles of a real emuMMC. The installer must
therefore ignore absent delta fragments (the planner does) and never expect them in the package.

## Ticket normalization (found by exporting installed games)

The console's stored copy of a ticket is byte-identical to the package's, except that some tickets are
normalized on install. 158 of the 510 tickets in the library have the master key revision byte (body offset
0x145) at 0 and the generation in the properties field (0x146); the installed copy of such a ticket has the
generation in 0x145 and 0 in 0x146 (Pokemon Quest base: the NSP has 0x145=0, 0x146=4, the card has 0x145=4,
0x146=0). The installer applies the same normalization (`titles::normalize_ticket`, only for that exact
pattern) and otherwise copies tickets unchanged (signature included). Updates' tickets on the card carry a
0xff-filled signature where the original NSP has Nintendo's real one; the console accepts either, so the
installer keeps the package's signature. Certificate chain order inside a package (XS then CA or CA then XS)
does not matter. Absent `.cnmt.xml` files are not stored by the console.

## Save container write semantics (`SaveEdit`, `save-edit`)

`core/savefs/edit.rs` extends the proven single-file `replace_file` into a full editor: `SaveContainer::edit()`
returns a `SaveEdit` with `write_at` (in-place partial writes), `set_file` (create, replace or resize to any
length), `delete_file`, `create_dir`, `delete_dir` and `commit`, which writes everything as ONE commit.
`apply_ops` applies a list of `EditOp`s and proves the result before returning it: re-parse, file system
structure check, full verify (header hash, header CMAC, every hash of every block in use, the FAT tree of
version 0x50000 saves), every touched file compared with the intended content and every untouched file
compared with its hash from before. `save-edit` is the CLI for it (copies only: `--out` must not exist).

Proven on copies of real emuMMC saves (`scratch/nsp-lab/pq`): the content database grown by 100 bytes and by 500 KB
and shrunk back; ns records deleted, recreated, added and resized (544 -> 568 bytes); `/index` patched in
place; and the real update and DLC installs of Pokemon Quest reproduced operation by operation on the ES
ticket save (`e1`), the content database (`0121`), required versions (`0045`), version list (`0180`, version
0x50000) and ns records (`0040`) with every file byte-identical to what the console wrote; every one of the 107
real saves passes the structure check and the allocation-aware verify. Journal, duplex and commit-id bytes
legitimately differ from the console's own commit.

What was learned about the layout:

- **Tables.** Entry 0 of the directory and the file table is `{ high-water mark u32, capacity u32 }` with the head
  of the free entry list at +0x5c; entry 1 holds the head of the used list at +0x5c. New entries come from the
  free list first, then from the high-water mark. A full table grows by one whole block appended to its
  allocation chain (capacity = bytes / 0x60, entries may straddle blocks). Invariant checked after every edit:
  used + free + 2 = high-water mark. A directory entry is `{ parent u32, name[0x40], next sibling +0x44, first
  child directory +0x48, first file +0x4c, next in list +0x5c }`; a file entry is `{ parent, name, next sibling
  +0x44, start block +0x48, length u64 +0x4c, next in list +0x5c }`. Names are at most 0x40 bytes.
- **Allocation table.** Entry *e* is data block *e - 1*; entry 0 `next` is the head of the free list. A node is
  one entry, or a range: the start has the high bit in `next`, its second entry holds `flag | start` in `prev`
  and the last entry index in `next`. The first node of a chain has `prev = flag`; later nodes point back at the
  START of the previous node. Free chains and file chains use the same encoding, free lists keep ranges, and a
  range at the head is split by taking its first entries (the new head then has `prev = flag`). The editor
  rebuilds a chain from a node list, merging adjacent runs into ranges as the console does.
- **Journal.** Every changed data block moves to the lowest free physical block. The free bitmap is longer than
  the physical journal region (for example 4096 bits for 160 real blocks): only bits below the size of the
  remap segment that holds the journal data are real. A commit therefore needs at least as many free physical
  blocks as changed data blocks and refuses clearly otherwise (`spare_journal_blocks`).
- **Integrity tree.** Changed data block hashes go into level 2, and each changed block's hash is propagated up
  to level 0 and the master hash for any number of blocks per level (the older commit assumed one).
- **Version 0x50000.** The FAT has its own tree: an IVFC header at 0xAD8 with three levels (two hash levels and
  the FAT itself) and its own salt source at 0xB78. Block hashes use the same labels as the main tree (level 0 =
  master, 1, 2). Its master hash is at the main master hash offset + 0x40 (0xC60); the slot after it (0xC80)
  did not change across several commits of a real save and is left untouched.
- **Preallocated files.** The tail of a large preallocated file (the 1 MiB version list, the ticket arrays) holds
  stale bytes that differ between snapshots without meaning; blocks that are free keep stale hashes, which is why
  `verify` now reports `invalid_allocated` separately (`all_ok` ignores free blocks, `all_ok_strict` does not).

Empty files own no block: real saves store `start block = 0x80000000` with length 0 (seen in `mark`,
`valid.bin`, `na_required`), and the editor does the same. Limits that remain: the top hash level must be one block; the FAT
master hash slot after the current one is not rotated; a commit larger than the save's spare journal blocks
must be split into several commits by the caller; the SD card's own saves (`Nintendo/save/*`) are wrapped in
the console-specific NAX0 layer and must be unwrapped first.

## SD-card storage (NAX0), decoded and verified on real cards

Implemented in `core/sdstorage.rs` (`sd-ls`, and `installed-titles --sd` for SD-stored titles). Everything the
console keeps under `Nintendo/` on the SD card (content NCAs and the SD saves) is wrapped in a NAX0 container.
The derivation follows Switchbrew's NAX0 page and hactool's NAX0 support (SciresM/hactool, ISC licence);
the implementation is independent and was confirmed against real files (see "Proof" below).

**Container.** Header of 0x4000 bytes (only the first 0x80 are used; the rest is unused): `0x00` HMAC (32), `0x20`
magic `NAX0` (8 bytes; `NAX1` on newer consoles has 0x10 zero bytes at +0x10), `0x28` two wrapped AES-128 keys
(2 x 16), `0x48` content size (u64, relative to 0x4000), `0x50` padding. The body starts at 0x4000 and is AES-128-XTS
with 0x4000-byte sectors and a big-endian sector-number tweak (sector 0 is the first body sector); the file is padded
to whole sectors. A file over 0xFFFF0000 bytes is split into chunk files `00`, `01`, ... (FAT32 file limit). On a real
console every NCA is a folder `<content id>.nca/` holding the chunk files, even a 19 KB one.

**Key derivation.**
1. SD seed = bytes 0x10..0x20 of `/private` in NAND save `8000000000000043`. Bytes 0..0x10 of that file are a token
   that must equal `Nintendo/Contents/private` on the card (the console refuses a card whose token differs). The seed
   is not on the card.
2. `sd_kek = generate_kek(sd_card_kek_source, master_key_00, aes_kek_generation_source, aes_key_generation_source)` where
   `generate_kek`: `kek = AES-ECB-dec(master, kek_seed)`, `src_kek = AES-ECB-dec(kek, source)`, `out = AES-ECB-dec(src_kek, key_seed)`.
   The same chain with `header_kek_source` reproduces `header_key` (a self-check).
3. For each of `sd_card_save_key_source` (saves) and `sd_card_nca_key_source` (content), 32 bytes: XOR byte i with
   `seed[i & 15]`, then AES-128-ECB-decrypt both blocks with `sd_kek`. Result: the 32-byte SD key K (K[0..16] derives
   a file's keys, K[16..32] authenticates its header).
4. Per file: `wrap = HMAC-SHA256(key = K[0..16], data = path)` (32 bytes); the two header keys are AES-128-ECB-decrypted
   with `wrap[0..16]` and `wrap[16..32]` and form the XTS key pair.
5. Header check: `HMAC-SHA256(key = header[0x20..0x80] with the decrypted keys, data = K[16..32])` must equal the header's
   first 32 bytes. (The roles of key and data are easy to swap; with the swap nothing validates.)

**Path used in step 4.** Relative to the folder of the file's kind, forward slashes, leading `/`: a save
`Nintendo/save/8000000000000124` uses `/8000000000000124`; an NCA `Nintendo/Contents/registered/3D/<id>.nca` uses
`/registered/<folder>/<id>.nca`. (The MAC rejects any other choice, which is how this was pinned down: a full-path search
over 8 candidate paths per file, 16 master key generations and both seed roles found exactly one hit.)

**Proof (real cards).** Main card emuMMC (a running console's data): all 6 saves decrypt to valid save containers and
re-encrypt (same key pair) to byte-identical header and sectors; the SD content database (`/meta/imkvdb.arc` of save
`8000000000000124`, 121876 bytes) parses as 228 `IMKV` entries and every one of the 228 SD-stored application records of
`installed-titles` is found in it; 670 of 674 NCA headers validate (the other 4 are empty or damaged folders from the
earlier FAT corruption); for the 16 smallest NCAs the NCA header decrypts with the console's header key and its recorded
size equals the decrypted size in all 16, and 8 hash to their content id (the other 8 are NCAs whose id is not their hash,
installed by tools that modify content). Test card: both saves validate; its content database save is an empty container
(no `/meta/imkvdb.arc`), so `installed-titles` reports no SD content.

**SD layout (observed).** `Nintendo/Contents/registered/<%08X of sha256(content id)[0]>/<content id>.nca/` (a folder of
chunk files; the hash rule matched all 674 real NCAs), `Nintendo/Contents/placehld/` (empty at rest; install-time files),
`Nintendo/Contents/private` (16-byte token), `private1` (32 bytes), `Nintendo/save/8000000000000124` (SD content meta
database save: one file `/meta/imkvdb.arc` in the same `IMKV` format as the NAND databases, keys include version and type),
`Nintendo/save/8000000000000000` and other `save/*` files, `Nintendo/Album`. All titles recorded with storage id 5 in the
ns application record live here.

**What an installer must write to put a title on the SD card.**
1. For each NCA: the plaintext NCA wrapped as NAX0 (`encrypt_nax`, a fresh random XTS key pair per file, kind `Nca`, path
   `/registered/<folder>/<id>.nca`), stored as folder `<id>.nca/` with chunk file `00` (and `01`... above 0xFFFF0000 bytes) and the
   archive bit set on the folder, as the console does.
2. A record in the SD content database: add the title's `IMKV` entry to `/meta/imkvdb.arc` inside the decrypted
   `8000000000000124`, then re-encrypt the whole save (key pair and header from `encrypt_nax`, kind `Save`, path
   `/8000000000000124`). A fresh card's save has no `/meta/imkvdb.arc` at all, so the installer must create the file
   (the save writer must support creating a file, not only replacing one).
3. The ns application record with storage id 5, the ES ticket and the version lists exactly as for NAND installs (see above).
Never write while the card is in use; build and verify on a copy first.

## Offline install and uninstall write path (`install`, `uninstall`; core/installer.rs, core/titleops.rs)

Applied only to a writable regular image FILE (never a card, device, symbolic link, read-only file or a backup
image name); a consistency check of the whole emuMMC (`installed-titles`, zero warnings) runs before and after.
Order of writes: content NCAs into USER first (each hashed while streamed, refused and removed when
`sha256[0..16]` is not the content id; NCAs above 0xFFFF0000 bytes are split into chunk files `00`, `01`, ...),
archive bit on the content folders, then the saves in the order tickets (`e1`), required versions (`0045`), version
list (`0180`), ns records and index (`0040`), content database (`0121`) last. Every save goes through the finished
save writer (`savefs::apply_ops`, which verifies its own result) and only the changed byte ranges are written
back into the SYSTEM FAT.

Reproduced from real installs, record by record (Pokemon Cafe Mix base+update, Pokemon Quest base, update and
Expedition Pack installed on a rehearsal image that started in the real card's pre-install state, compared with
the real card's saves): the ns application records are byte-identical except the registration time (0x68); the
version list and required-version entries are identical (same positions); the ES list entries and ticket slots
are identical (same slot numbers 226 to 230) except the signature of the two update tickets (below); all five
content database entries are identical once sanitized as below; content folder attributes match (hash folders
0x10, NCA folders 0x30); `nsp-export` of the installed titles gives NCAs byte-identical to the original NSPs (19
of 19).

Rules learned while reproducing them:
- **Database entry** (`/meta/imkvdb.arc`): the console stores the CNMT's extended header with the required system
  version zeroed (Application and Patch, bytes 8..12) and, for patches, the extended-data size zeroed (bytes
  12..16) because the extended data itself is not stored. The installer does the same by default
  (`--keep-required-system-version` keeps the package's firmware requirement; `install-plan` warns when the
  emuMMC firmware is older). Entries list the meta NCA plus every non-delta content.
- **ns record**: byte 0x72 is 1 for a new application installed from its base and +1 per update install (an
  identical reinstall does not count); an add-on changes nothing in it. Records stay in title id order.
- **ns index**: the touched application moves to the front with change counter `header + 5`, new applications get
  flags 1, and the header counter becomes that value plus 3.
- **Version list**: a new application is inserted (sorted, after the zero sentinel) with version 0; an update sets
  both version fields of the APPLICATION id; every install stamps the header time; an add-on only stamps it.
  **Required versions**: a new application is appended with version 0, an update sets its version.
- **Tickets**: stored zero-padded to 1024 bytes after `normalize_ticket`; the end marker slot moves down one slot.
  The console's copy of an update ticket carries a 0xff-filled signature where the NSP has Nintendo's real one;
  the installer keeps the package's signature (both are accepted).
- **Cache** (`8000000000000041`): never written; it is keyed by application, version and language.

Uninstall (every step still `lab_verified: false`, so `--unverified-ok` is required): removes the content database
entries, the record (or the whole `/kvs` file and index entry), the version-list and required-version entries and
the tickets (later slots shift down, the end marker moves up), then deletes content files no other title uses.
Round trip on the rehearsal image (install everything, uninstall everything): the USER file map is identical to
the original (191 files, none added, removed or changed), `0121`, `0045` and `e1` are byte-identical to the
originals, `0040` differs only in the index counters (and stale bytes beyond the entry count, which the writer
zeroes), `0180` only in the header time. Empty hash folders under `Contents/registered` remain after an
uninstall. What no real console run has confirmed: that the console accepts the result (boot test), the ns
revision byte semantics beyond 1 and 2, and every uninstall step.

## Lab round 5: a base game installed to the SD card by the console (Big Pharma, 308 MB)

Captured with `scratch/sd-lab/0-before` and `1-after` (all 107 SYSTEM saves, the card's `Nintendo` folder, a
file tree). Installing to the SD card changed 31 SYSTEM saves (the same set as a NAND install, except that the
user content database `0121` did NOT change) and the SD card:

- **SD content files:** four NAX0-wrapped NCAs, `Nintendo/Contents/registered/<%08X of sha256(id)[0]>/<id>.nca/00`.
  The `.nca` folder has attributes 0x30 (directory + archive), the `00` chunk file 0x20. Each file is
  `0x4000 + NCA size` bytes (the 307068928-byte program NCA is 307085312 bytes). All four decrypt, hash to their
  content ids and re-encrypt byte for byte (`sd-ls --verify`). `placehld` stays empty.
- **SD content database:** `Nintendo/save/8000000000000124` keeps its size (21413888 bytes); decrypted, its
  `/meta/imkvdb.arc` is a 160-byte IMKV (it did not exist on the fresh card): one entry, key
  `{ title id, version 0, type 0x80 }`, value with 16-byte extended header and four content infos (meta NCA first,
  then program, control, legal). Identical in structure to a NAND entry.
- **NAND side:** `/kvs/<app>.val` with the storage record's storage id 5 (everything else as a NAND install:
  count 1, registration time, byte 0x72 = 1); `/index` entry inserted at position 1 with flags 1, counter
  8645 = header counter 8640 + 5, header counter 8648 (+8) and entry 0's counter set to 8648; version list and
  required-version lists gain one record (counts 98 -> 99); ES tickets list/ticket slot 231 (the next free slot).
  `Contents/private` unchanged; `private1` and `Nintendo/save/8000000000000000` change at every console boot, not
  with installs.
- Tickets: common, as in the NAND installs. Nothing was written to the USER partition.

## Delta files (copy-on-write install onto a card), `core/overlay.rs`

A delta is built from a copy-on-write overlay over a card or image that is only ever opened read-only: reads come
from the base wherever the overlay holds no page, writes go to 4 KiB pages of a private spill file (an index of
page number to slot is the only thing in memory), and the pages whose bytes differ from the base are exported.
Pages rewritten with identical bytes are dropped; consecutive pages merge into ranges of at most 64 MiB.

Layout (little endian): `"SSMDELT1"`, u64 manifest length, the manifest as JSON, zero padding to a multiple of 4096,
then the data region with the new bytes of every range in manifest order. The manifest holds: `format` (1), `kind`
(`install` or `undo`), `created`, `tool`, `description`, `target` (card `label`, `source` block device or image file,
`device_size`, `mbr_signature` = disk signature bytes 0x1b8..0x1bc, `first_sector_sha256`, `base_offset` of the
emuMMC GPP), `window` (the GPP byte range: ranges may lie only inside it), `partitions` (name, start, length, for
review), and `ranges` (`offset`, `length`, `data_offset` relative to the data region, `old_sha256`, `new_sha256`).
An **undo** file has the same layout: the same ranges, the old bytes as data and old/new hashes swapped, so applying
it restores the card (apply refuses unless the card holds the delta's new bytes).

Apply rules (one implementation, the Rust `core/deltaapply.rs` / `core/cardapply.rs` behind `delta-apply`, which the app, the MCP server and the queue use too; the real-card applies of the labs recorded here ran through a shell and Python helper with the same gates that has since been removed): block device only; size, disk signature and first sector must match the
target; every range inside both the delta window and the emuMMC partition passed by the wrapper; ALL old hashes
verified before the first byte is written (a card that changed, or half-applied, is refused untouched); the undo file
is written and re-read first; only the listed ranges are written; read back and hashed after. Findings from proving it:
a "read-only" view of the overlay must refuse writes (the FAT library writes its info sector back on drop, which put
the free-cluster count into the first overlay run); FAT directory entries carry wall-clock timestamps, so two
installs of the same package differ in a few directory-entry time bytes (offsets 13, 14, 22 of an entry) even
without an overlay.

## Lab round 6: uninstall labs (captures `scratch/sd-lab/u0-before` ... , compared with `lab-diff`)

**Step 1: DBI deletes the Expedition Pack DLC of Pokemon Quest (NAND).** 31 saves changed. Observed:
- The DLC's two NCAs are deleted from USER; its entry is removed from the NAND content database `0121`.
- ns record: the DLC's storage record is removed (`count` 3 -> 2, file 568 -> ... bytes shorter by 24); the byte at
  0x72 went 2 -> 1 (hypothesis: it counts base/update installs minus removals); the time at 0x68 is rewritten
  to the removal time (installs did not touch it).
- ns `/index`: the application's entry moves to position 1 (behind the most recently launched entry), its flags
  go 0x1 -> 0x3 (bit 0x2 set: "something was removed", seen on never-launched apps in the clone), counter =
  header counter + 5; header counter +7.
- **The ticket stays in ES** (the ticket list is unchanged): removing content does not remove the ticket, so the
  uninstaller's default is to keep tickets. The version list and required-version lists did not change.

## Installing to the SD card (storage id 5): write path, proven against the console

`install --target sd --sd-root ROOT` (core/sdinstall.rs) reproduces what the console wrote in lab round 5 (Big
Pharma installed to the SD by DBI). Replayed on the console's BEFORE state (`scratch/sd-lab/0-before`) and
compared with its AFTER state:

- **SD content database:** the decrypted `/meta/imkvdb.arc` is byte-identical to the console's (160 bytes, same IMKV
  entry as a NAND install); the save keeps its size and verifies (header CMAC included). On a card that never had a
  title installed the save has no `/meta` directory and no database file, so the writer creates the directory and
  the file (`EditOp::Mkdir` + `Set`).
- **SD save header key:** SD saves are signed with a different AES-CMAC key than system saves (`save_mac_key` does not
  verify them). It is `AES-ECB-decrypt(kek, save_mac_sd_card_key_source XOR sd seed)` with
  `kek = AES-ECB-decrypt(AES-ECB-decrypt(master_key_00, aes_kek_generation_source), save_mac_sd_card_kek_source)`
  (the short chain, no `aes_key_generation_source` step), found by testing the variants against the real save
  (`sdstorage::derive_sd_save_mac_key`).
- **Content files:** each NCA is written as a folder `Contents/registered/<%08X sha256(id)[0]>/<id>.nca/` holding the
  NAX0 file `00` (further chunks `01`, `02`... every 0xFFFF0000 bytes of the whole NAX0 file). Per file: a fresh
  random XTS key pair, path `/registered/<hash>/<id>.nca`, header + body encrypted sector by sector (0x4000
  sectors, big-endian sector tweak). The body is NOT padded on disk: a file is exactly `0x4000 + NCA size` bytes and
  the last sector is partial (XTS works block by block, so encrypting the zero-padded sector and keeping the prefix
  is its inverse). File names and sizes equal the console's four files exactly.
- **FAT attributes** (read from the real card and reproduced on a real FAT mount): the `<id>.nca` folder has the archive
  bit (0x30), the hash folder and `registered` are plain directories (0x10), the chunk file is 0x20. On Linux the
  archive bit of a folder is set with the FAT ioctl (`FAT_IOCTL_SET_ATTRIBUTES`, no root needed); on a non-FAT scratch
  folder the install reports `archive_bits_pending`.
- **NAND records:** identical in format to a NAND install except storage id 5; `8000000000000121` (user content DB) is
  not touched. The replayed ES save (ticket list and ticket), required versions, version list records and the
  Big Pharma ns record equal the console's byte for byte. Differences from the console's after-state, all boot
  effects: the version-list time stamp (+1 s), the position of the new application in `/index` (the console had
  already re-sorted the application it launched at the next boot to the front; the new entry's flags 1 and counter
  8645 and the header counter 8648 are identical) and the play statistics of that launched application.
- **Order of writes:** content files, the SD content database, then ES, required versions, version list and the ns
  records last, so a title appears only when everything it needs exists. A card whose `Contents/private` token differs
  from the emuMMC's NAND `/private` is refused. The main card (label `SWITCH SD`) is refused.
- **Uninstall of SD titles:** the NAND records are removed first (`installer::apply_uninstall`), then the SD
  database entries and the NAX0 folders no other title uses (empty hash folders go too). On a scratch card the SD
  tree returned to its original file list exactly; the database file stays as an empty IMKV (12 bytes) where the
  card had none. A base-only SD game is lab-confirmed on a console (lab 3); the memory-card half now runs as the finish step
  `uninstall_finish` after the delta is applied (see 'Finish journal'), proven on the real card (Stencil Art: one database
  entry, four files, safe to run twice, console checked afterwards). Add-ons and updates stored on the SD card are not confirmed.
- **Export (`nsp-export --sd ROOT`)** streams SD-stored titles through the NAX0 reader and hash-checks each NCA
  against its content id: Big Pharma from the real card and from a scratch install, and an SD-stored DLC from the
  main card (read-only), are byte-identical to the library originals (NCAs, ticket, certificate chain; only
  `.cnmt.xml`, which the console never stores, is absent).

**Step 2: Sphaira deletes the Pokemon Quest update (v65536, NAND)** (capture `u2-update-removed`). Observed:
- The update's four NCAs are deleted from USER; its entry is removed from the NAND content database `0121`.
- ns record: the patch's storage record is removed (`count` 2 -> 1); the byte at 0x72 stayed 1 (so it is not a
  simple installs-minus-removals counter: 2 -> 1 for the DLC removal, 1 -> 1 here); the time at 0x68 is rewritten.
- ns `/index`: entry stays at position 1, flags stay 0x3, counter = header counter - 2 after the header counter
  moved +13 (the header counter also moves when the console runs).
- Required versions (`0045`): the application's version 65536 -> 0. **The version list (`0180`) is unchanged**
  (it still lists 65536 for the application).
- **The ticket stays** in ES (ticket list unchanged), as in step 1.

## Sphaira / libnx reference (what the console services are asked to do)

Sources read (2026-11-26): Sphaira `sphaira/source/yati/yati.cpp` (`InstallInternal`, `RemoveInstalledNcas`,
`RegisterNcasAndPushRecord`, `GetLatestVersion`, `ImportTickets`, `InstallCnmtNca`), `yati/nx/ns.cpp` (`PushApplicationRecord`,
`DeleteApplicationRecord`, `SetLowestLaunchVersion`), `yati/nx/ncm.cpp` (`Register`, `DeleteKey`), `yati/nx/es.cpp`
(`ShouldPatchTicket`, `PatchTicket`), `ui/menus/game_menu.cpp` (`DeleteMetaEntries`, `DeleteGames`, `ArchiveEntries`);
libnx `ns.h`, `avm.h`; Switchbrew NS services (`ApplicationRecord`, `ApplicationEvent`); Awoo Installer
`source/install/install.cpp`. Sphaira's installer drives the real ns/ncm/es/avm services, so its calls are the ground
truth for what the console itself writes.

**Install, per title (Sphaira, in this order):** write NCAs through ncm placeholders (`CreatePlaceHolder`, write,
`Register`, deleting an existing content id first); `esImportTicket(ticket, cert)` after `PatchTicket`;
`RemoveInstalledNcas`; register; `ncmContentMetaDatabaseSet` + `Commit`; `nsPushApplicationRecord(app id, event, one
ContentStorageRecord{key, storage id})`; then `avmPushLaunchVersion(app id, latest)` (Horizon 6.0+).
- *Content database value* = `ContentMetaHeader` (content count = non-delta contents + 1, storage id byte 0) + extended
  header + the meta content info + the non-delta content infos; delta fragments are skipped, **no extended data and no
  content-meta infos are written** (matches the console's DB entries we captured). The optional setting "lower system
  version" zeroes `required_system_version` of applications and patches: our zeroed field in the DBI labs is such an
  installer option, not something ncm does by itself (the offline installer should keep the package's value unless asked).
- *Patch install* first removes **every** previously installed patch of the application, in all storages, deleting the
  contents they own (any other type: only the same title id).
- *Ticket*: es stores what it is given. Sphaira (like nxdumptool) rebuilds a common ticket as a fake-signed standard NSP
  ticket only when the RSA signature does not verify: signature type 0x10004 with 0xFF signature, issuer
  `Root-CA00000003-XS00000020`, format version 2, **master key revision := key generation of the NCAs (rights id last byte)**,
  properties cleared, rights id kept. That is the normalisation seen on the console (158 of 510 tickets); it is done by
  the installer, ES does not do it. Awoo and Sphaira never touch ES again after import.
- *Application record*: `nsPushApplicationRecord` (ns cmd 16) takes `last_modified_event` (u8), the application id and an
  array of `ContentStorageRecord`; the same call creates the record or adds/replaces the given storage records.
  Sphaira and Awoo push event `3` (Sphaira's `ApplicationRecordType_Installed`; the other values it names: 0 Running,
  4 Downloading, 5 GamecardMissing, 6 Downloaded, 0xA Updated, 0xB Archived). DBI pushed event `1`
  (Switchbrew `ApplicationEvent` 1 = LocalInstalled; its table also lists 0 Launched, 2 DownloadStarted,
  3 GameCardInserted, 4 Touched). Both launched games in our labs.
- *Not done by Sphaira on install*: no `nsInvalidateApplicationControlCache` (defined in `ns.cpp`, unused), no
  `nsDeleteRedundantApplicationEntity`, no `avmUpgradeLaunchRequiredVersion`, no version-list import.

**Uninstall (Sphaira `DeleteMetaEntries`, the per-title delete used for an update or DLC):**
1. `ListApplicationRecordContentMeta` (current storage records of the application).
2. For each selected content meta: `ncm::DeleteKey` = delete every content file of the key from the storage,
   `ncmContentMetaDatabaseRemove`, `Commit` (only for BuiltInUser and SdCard storage), then drop that record from the vector
   (`erase_if` by title id).
3. On scope exit, in this order: `avmPushLaunchVersion(app id, max version of the REMAINING records)` and then
   `nsDeleteApplicationRecord(app id)` followed by `nsPushApplicationRecord(app id, event 3, remaining records)`.
- Whole application: `nsDeleteApplicationCompletely(app id)` ("Delete"); archive: `nsDeleteApplicationEntity(app id)`
  ("Archive", keeps the record). Their internals (tickets, save data) are not documented in the sources read: **unconfirmed**.
- **ES tickets are never deleted by any of these calls** (no `esDeleteTicket` anywhere): consistent with lab round 6.

**Mapping to our captures (lab round 6 used Sphaira's delete):**
- `/index` entry = `nn::ns::ApplicationRecord` (Switchbrew): `{ application id u64, last_event u8, attributes u8, reserved
  6, last_updated u64 }`. Our "flags" word is `last_event | attributes << 8`: after Sphaira's re-push the low byte is `3`
  (the event it pushes); DBI installs left `1`; `0x10`, `0xc` etc. are events written by the console itself (launch).
  The third field is `last_updated`, a monotonic sequence number, and entries are kept most recently updated first;
  `DeleteApplicationRecord` + `PushApplicationRecord` is why the entry moved to the front with a new number and why the
  time at 0x68 of the `.val` was rewritten (the record is destroyed and rebuilt, so any play statistics in its header
  are lost for a delete+push; our partial uninstall should keep them).
- Required versions (`0045`) = avm launch-required-version list: `avmPushLaunchVersion` *sets* (it can lower) the value to
  the highest remaining record version: removing the DLC left 65536 (update still there), removing the update set 0.
  Install sets it to the highest version of the application's installed content (`GetLatestVersion`: the patch version
  for a patch, otherwise the max over the content database for the application).
- Version list (`0180`) = avm version list (`AvmVersionListEntry { application id, version, required }`, filled by an
  importer): Sphaira's delete does not touch it, matching "unchanged after the update removal". What wrote it during the
  DBI install is **unconfirmed** (neither Sphaira nor Awoo call avm for it).

**Unconfirmed / for a Sphaira install lab:** the ns record header byte at 0x72 and the u32 at 0x68 (0x68 changes on
delete+push and not on install; 0x72 was 1 after base, 2 after update, 2 after DLC (DBI) and 1 after both Sphaira
removals: not explained by any code read), the header counter rule of `/index`, whether ns or avm writes the version list.
Installing one game with Sphaira (known call sequence) and capturing before/after would settle all three.

**Validation aids in Sphaira:** its Games menu lists installed applications with their content metas per storage
(`title::GetMetaEntries`, read through ns/ncm, so it shows what the console believes) and can export installed titles
as NSP/NSZ (`BuildNspPath`, optional common-ticket conversion), an independent check for `installed-titles` and
`nsp-export`; the code logs with `log_write` throughout (log location not verified).

**Step 3: Sphaira deletes a whole application stored on the SD card (Big Pharma, base only)** (capture
`u3-bigpharma-removed`, diff against `u2-update-removed`). Observed:
- The four SD content files are deleted; the four hash folders under `Contents/registered` stay (empty).
- The SD content database `8000000000000124` keeps its size; decrypted, `/meta/imkvdb.arc` is an empty IMKV
  (12 bytes: header with 0 entries).
- The ns record file `/kvs/<app>.val` is deleted and the application's `/index` entry is removed (51 -> 50
  entries; the other entries keep their flags and counters and move up one position); the index header counter
  rose by 3.
- **Not touched:** the NAND content database `0121` (SD title), the **ticket** (ES list still holds 232 tickets,
  the title's included), the version list `0180` (the removed application's record stays) and the required
  versions `0045` (its entry stays at 0).

**Step 4: Sphaira deletes a base-only application stored on the NAND (Pokemon Quest base)** (capture
`u4-quest-base-removed`, diff against `u3-bigpharma-removed`). Same pattern as step 3, on the NAND: the four USER
content files are deleted, the NAND content database `0121` loses the application's entry (7 -> 6), the ns record
file is deleted and the `/index` entry is removed (50 -> 49; the header counter moved +9, with console activity in
between). The ticket stays in ES, and the version list `0180` and required versions `0045` are untouched. So
removing a whole application never touches tickets, `0180` or `0045`; removing a patch or add-on lowers `0045` to
the highest remaining patch version.

## Uninstall semantics implemented (replayed against labs 1 to 4)

`core/installer.rs` (`uninstall_edits`), `core/titleops.rs` and `core/uninstallplan.rs` now mirror what the console did
in the uninstall labs. Replay harness: the ignored tests `lab_replay_of_the_console_uninstall_*` in `installer.rs`
(they need the captures under `scratch/sd-lab`: `u0-before` .. `u4-quest-base-removed`); each applies the uninstall edits
to the before-state saves and compares every save file with the console's after-state.

| Lab | Removal | Replay result |
| --- | --- | --- |
| 1 | DLC of a NAND game | content DB, version list, required versions, ES: identical files; the ns record is byte-identical (same time stamp); `/index` entry at the same position with the same flags and counter, header counter equal; the two USER files removed are the console's |
| 2 | update of a NAND game | the same, required versions 65536 -> 0 identical; index entry counter and header differ by the console's own activity between captures (ours 8660/8662, console 8666/8668) |
| 3 | base-only application on the SD card | all four saves identical, ns record file gone, `/index` equal in entries and header counter (+3); SD database an empty IMKV; SD content files equal |
| 4 | base-only application on NAND | all four saves identical, ns record file gone, index entries equal except the launched entry's counter (the console touches it), USER files removed equal |
| cascade | Pokemon Quest base + update + DLC removed as one cascade from `u0-before`, Big Pharma (SD) as a separate removal, compared with `u4-quest-base-removed` | content DB, version list, required versions, ES: identical files; both ns record files gone and every other ns record identical (except the launched application's play statistics, which the console changes); index: 49 entries equal in id and flags and in counter except the launched entry (ours 8648, console 8677, console activity); header ours 8668 vs 8680; the 10 USER files and the SD database and files removed equal the captures |

Rules (one place, so the write path and the plan cannot drift apart):
- **Partial removal (patch or add-on):** delete the content nothing else uses; remove the content-database entry
  (NAND `0121`, or the SD card's `0124` for SD titles); remove the storage record from the ns record, keeping the
  header (play statistics) but stamping the time at 0x68 and resetting the byte at 0x72 to 1; `/index`: the entry
  moves to position 1 (stays at 0 if it is there), event byte 1 -> 3 (other flag bits kept), counter = header + 5,
  header = counter + 2; required versions: the application's entry becomes the highest update still installed (0 when
  none); version list `0180` untouched; tickets kept.
- **Cascade (removing an application together with its update and add-ons, the default):** never observed as one
  operation. It is applied as the sequence the labs captured: every add-on on its own, then every update, then the base
  as a whole-application removal, each step with the rules below and one commit per step and save (required
  version lowered stepwise, tickets kept, version list untouched). Each step type is lab-confirmed on NAND (add-on,
  update, base-only) and for a base-only application on the SD card; add-ons and updates stored on the SD card are
  not, so a cascade or partial removal that includes them stays flagged unverified.
- **Whole application:** delete the content nothing else uses, the content-database entry, the ns record file and the
  `/index` entry (other entries keep flags and counters; header counter +3); required versions, version list and
  tickets untouched. On the SD card the emptied hash folders under `Contents/registered` stay, as on the console.
- **Tickets:** kept by default (`--keep-tickets false` also removes them; unconfirmed: no lab removed a ticket).
- **Install side:** a patch install already replaces the older update (same title id: content-database entry, ns record
  and the old version's content are replaced) and sets the required version to the new highest version.

**Byte 0x72 of the ns record is still unexplained.** Observed: base install -> 1, update install -> 2, DLC install
unchanged, DLC removal 2 -> 1, update removal 1 -> 1, and the base-only records left by labs 3 and 4 had 1. The
rule implemented is "reset to 1 on any partial removal" (Sphaira deletes the record and pushes it again). A decrement
fits the same observations and differs only for counters of 3 or more. **Not confirmed.**

Still unconfirmed on a real console: removing add-ons or updates stored on the SD card, ticket removal, a base
removed in one shot while its update and add-ons are attached (the cascade is the proven sequence instead), and the
0x72 rule above.

## Title metadata: Control content, NACP and icons

Implemented read-only in `core/titleinfo.rs` (`title-info`, `installed-titles --metadata`). A title's Control
content (ncm content type 3) is an NCA whose RomFS holds `control.nacp` and `icon_<Language>.dat`.

- **Which Control:** the newest installed patch's Control content overrides the base game's (as on the
  console's menu); a patch without a Control falls back to the base. Add-on content has no Control. For a package
  the same rule applies over its metas.
- **NACP** (0x4000 bytes, offsets verified against Switchbrew's NACP page): 16 title entries of 0x300 bytes
  (name 0x200 + publisher 0x100, UTF-8, NUL padded; entry order American English, British English, Japanese,
  French, German, Latin American Spanish, Spanish, Italian, Dutch, Canadian French, Portuguese, Russian, Korean,
  Traditional Chinese, Simplified Chinese, Brazilian Portuguese); `StartupUserAccount` at 0x3025, `AttributeFlag`
  at 0x3028, `SupportedLanguageFlag` at 0x302C (bit *n* = entry *n*), `ParentalControlFlag` at 0x3030,
  `PresenceGroupId` at 0x3038, `DisplayVersion` (16 bytes) at 0x3060, `AddOnContentBaseId` at 0x3070,
  `SaveDataOwnerId` at 0x3078, user account and device save data sizes at 0x3080..0x30A0. Polish and Thai
  entries exist only on firmware 21.0.0+ and are not in this table.
- **Icons:** `icon_<Language>.dat` is a 256x256 JPEG (about 60 to 100 KB). The shown language is the one of the
  best name (American English first, then British English, then the first filled entry), falling back to American
  English and then to any icon. The icon cache names a file `<application id>-v<version>-<first 8 hex of the
  Control content id>.jpg`: the Control content id changes whenever an update changes the artwork, so a stale icon
  is never served. Files are mode 0600 in a 0700 folder.
- **Crypto:** the Control NCAs of every title read so far use the key-area key (rights id zero). The reader also
  handles a rights id: the title key is the first 16 bytes of the ticket's title key block, unwrapped with
  `titlekek_<revision>` (revision = last byte of the rights id).
- **Storage:** NAND titles are read through the BIS-encrypted USER partition
  (`Contents/registered/<%08X of sha256(id)[0]>/<id>.nca/00`), SD titles through NAX0 (`core/sdstorage.rs`).
- **Verified on real data:** the five NAND titles of the TESTSD emuMMC and Big Pharma on its SD read correctly;
  the icons are real artwork; the icons extracted from the library NSPs (Quest update, Cafe ReMix update, Big
  Pharma) are byte-identical to the installed ones. All 49 titles of the main card's emuMMC (48 on its SD) read
  with names, versions and icons.
- **Damaged records:** one meta NCA record on the main card reports 54975581392384 bytes (FAR: Lone Sails): the
  size sums skip content above 1 TiB and warn.

## Lab round 7: Move Data Between System / microSD Card (console, captures `m0-before`, `m1-bigpharma-to-nand`)

**Move Big Pharma (base only, launched before) from the SD card to the internal (NAND) storage.** 28 saves changed.
Observed:
- The four content files are written to the USER partition (`Contents/registered/...`, same hash folders) and
  deleted from the SD (the empty hash folders stay).
- The NAND content database `0121` gains the application's entry (9 -> 10); the SD content database `0124` ends
  up as an empty IMKV (12 bytes).
- The ns record keeps everything (play statistics, registration fields); only the storage record's storage id
  changes 5 -> 4, and the eight-byte field at header offset 0x10 (an id seen on launched applications:
  `0x010077e00f30e800`, the application id + 0x800) is cleared to zero.
- ns `/index`: the entry (position 0 because the application had been launched) gets flags `0x210 -> 0xf` and
  counter = the new header counter (8730 -> 8733). Position is unchanged.
- The ES tickets, the version list `0180` and the required versions `0045` are untouched.
Open: the same move for an application that was never launched, with an update and DLC (Pokemon Quest, NAND ->
SD) to see the index flags for a non-launched entry and the handling of several records.

## Compressed and multi-title sources in the installer

`install` and `install-plan` accept NSZ, XCZ and XCI. A compressed content file (`<id>.ncz`) is streamed through
`ncz::NczReader` straight into the NAND (USER FAT) or SD (NAX0) write path; the ORIGINAL NCA bytes that come out
are hashed as they pass and compared with the content id before the file is committed, so a damaged package
installs nothing. The size used for space checks, chunking and the content database is the decoded NCA size from the
content meta (an NCZ's own size is only the size of the file in the package). Meta NCAs, tickets and certificates are
never compressed. An XCI also carries the console's `update` firmware and a `logo` partition: only the game's own
`secure` partition (or `normal` on very old dumps) is installable, and every title inside it is planned. An XCZ keeps
the original partition sizes in its root table although its files are smaller, so those root entries may extend past
the end of the file; the inspector ignores that complaint for XCZ only and every content file is verified on its own.
Real-data proof: a small real NSP re-packed as an NSZ (`ncz::wrap_nca_as_ncz`: valid NCZ, single plaintext section,
not as small as a real compressor's output) installs content files byte-identical to the original NCAs (ignored test
`real_nsp_repacked_as_an_nsz_installs_the_original_bytes`).
A bug found with a real XCI: the content meta of an XCI is named `secure/<id>.cnmt.nca`; the installer looked it up by
the prefixed name in a table keyed by bare file names.

## Persistent install queue

`core/queue.rs`: a JSON file of operations (install package, uninstall title, move) with a per-item state
(waiting, in progress, ready to apply, finishing, done, needs attention) and atomic, owner-only writes. Ordering uses the content
meta read when a package is added, never its file name: per application base < update < extra content for installs,
extra content < update < base for removals. Installs for one card are prepared in ONE pass (later titles see the
earlier ones); each removal is its own batch. Running never writes a card: a batch produces a delta (or writes an image
file) and the queue stops at "ready to apply" unless the caller supplies the apply step. Every step is idempotent:
a state is saved before and after each step; a step still marked "in progress" after a crash is retried; a delta already
on the card is recognised by its bytes (`delta_state`), a delta the card has moved on from is prepared again. Tests inject
a crash at every checkpoint of a run and require the same final card state as an uninterrupted run.

A queued **move** or **removal** is a build (`api::move_build` / `api::uninstall_build`: for a move the card's files are
written directly and the console side goes into a delta; a removal's console side is a delta and its card files are
untouched), the delta applied like any other, and then the card-side half (`api::move_finish` /
`api::uninstall_finish`, both safe to repeat).
Between the two the item is `finishing` (the delta is on the card; only the cleanup is open): that state is saved before
the cleanup runs, a failed cleanup keeps it (with the reason in `note`, holding the card's later steps back) and the next
run retries exactly that step, never the build. Crash tests cut a queued move at every checkpoint.

## Card health, space map and advisor

`core/cardhealth.rs` (`card-health`): read-only. Console storage is read through the BIS-encrypted FAT of USER (walk of
`Contents/registered`, sizes, archive attribute, empty folders, placeholders, optional hashing of the smallest N files);
the memory card through `sdstorage::list_registered`. A content folder with nothing inside counts as missing, not as
content. Findings carry a three-part plain-language message; technical text is under `details`. Games recorded on "a
memory card" whose files and database entries this card does not have are reported once, as information ("they live on
another card"), not as a problem. A recorded content size above 1 TiB (seen on a title whose meta file was written oddly
by its installer) is left out of totals and mentioned. Safe fixes are limited to setting archive bits and removing empty
hash folders.

### A game move left half done (lab round 7)

State left by the failed console move of Pokemon Quest (NAND -> SD, installed by this tool): the base's NCAs were copied
to the SD (NAX0) and added to the SD database, the base's ns storage record flipped 4 -> 5 and header bytes 0x11-0x17 and
0x1a zeroed, the menu entry's flag word became 0xc, but the NAND content database still lists the base, two of the base's
four content folders on the console storage are now EMPTY folders (the source delete had started), and the update and
extra content never moved. `installed-titles` reports "unreferenced content meta" for it. `card-health` detects the class
by evidence: a record on one storage that the other storage's content list still has, content present on both storages
(or the copy only as an empty folder), parts of one game recorded in different places, and the menu flag word (0xc is also
seen on healthy launched games, so it only supports the other evidence). Repair plans are file by file: ROLL BACK restores
to the original storage whatever is missing there from the other copy, points the records back, makes the content list
complete, deletes the duplicates only after an identical copy is confirmed, and restores the header field and menu flags;
ROLL FORWARD copies what is missing to the destination, adds the content list entries, flips the records, deletes the
source and clears the header field / sets the flag word 0xf. A plan exists only when every file exists on at least one
storage. These were plans only when written; they are applied by `move-repair` ('Move apply' below), which finished a half-moved
Big Pharma on the real card (2026-11-27). Names: the lab used `forward` (towards the storage the move was heading for) and `back` (towards where it
came from); `card-health` cannot tell which way a stopped move was heading, so those words were confusing. The choices are now
named by the outcome (`keep-on-console`, `finish-move-to-card`, `keep-on-card`, `finish-move-to-console`; the old words are
still accepted), see 'Move apply' below.

### Move model (`move-plan`) and the open question (resolved: see the subsections after it and 'Move apply')

> **Resolved (2026-11-27).** The open question below was answered by the later labs. H1 was right: the cause
> was two stored-data differences of OUR installer (missing patch extended data in the content database, and FAT folder
> entries the console does not write), not the move itself, so H2 (moves of such games fail for any installer) is out. After the two fixes a game installed by this tool (Quest base + update +
> DLC) moves in both directions like a native install, `move` and `move-repair` are implemented and proven, and `move-plan` no
> longer refuses other kinds of move (`lab_verified` is true). The text is kept as the record of how the cause was found.

Per record: copy content to the destination; add the destination content list entry; flip the storage id in the ns
record; delete the source content; remove the source content list entry. Per application: clear the header field at 0x10
(the update information) and set the menu flag word to 0xf. Confirmed on a console only for a base-only application moved
from the memory card to the console storage (Big Pharma). The Pokemon Quest move (base + update + extra content, console
storage -> card, installed by this tool) failed with "Corrupted data has been detected". Two hypotheses, not decided:
- **H1**: something in this tool's NAND installs of the update or the extra content (for example a record or content
  list detail the console checks during a move but not during normal use).
- **H2**: moves of applications with several records fail on this emuMMC for any installer.
A control experiment (a console-installed game with an update, Cafe Mix, moved NAND -> SD) will separate them; until then
`move-plan` refuses every other kind of move unless `--unverified-ok` and carries the known issue.

**Moves of applications with an update (captures `m2-quest-to-sd`, `m3-cafe-to-sd`, `r0-repaired`, `r1-cafe-moved`).**
- **Failure and cause.** Moving Pokemon Quest (installed by our installer) and Pokemon Cafe ReMix (installed by DBI)
  from the console storage to the SD card FAILED with "Corrupted data has been detected" (the console's own data check
  then reported nothing). Cafe ReMix failed before copying anything; Quest copied its base game (4 files to the SD, SD
  database entry, base storage record 4 -> 5, index flags `0x210 -> 0xc`, header field at 0x10 cleared) and stopped.
  Cause: the content database entries of the two UPDATES lacked the patch's **extended data** (PatchMetaExtendedData:
  180 bytes for the Quest update, 9780 for Cafe ReMix) although the packages carry it; native console installs keep it
  (37 of the 44 update entries in the main card's SD database; all 44 have header size field == trailing bytes).
  DBI and Sphaira-style installers drop it, and our installer mirrored DBI. After the entries were rewritten with the
  extended data (`install --reinstall --package <update>` replaces the entry in place; value 9932 bytes for Cafe:
  8 + 24 + 5 x 24 + 9780), the same move of Cafe ReMix (base + update) completed.
- **A completed multi-title move (Cafe ReMix, base + update, NAND -> SD).** Both storage records 4 -> 5 (ns record
  header unchanged), both NAND content database entries removed (10 -> 8) and both added to the SD database, nine
  content files moved to `Contents/registered` on the SD and removed from USER, the index entry gets flags
  `0xc -> 0xf` (event 0xf = move completed; 0xc = move started and interrupted) and counter = new header counter;
  tickets, `0180` and `0045` untouched. The console leaves empty `placehld` directories behind (empty folders, not
  unfinished downloads).
- Rule for the installer: store a patch's extended data (size field kept, data appended); zero only the required
  system version.

**Root cause of the remaining Quest move failures: FAT directory entries written by the FAT library (found by
`fat-dump`).** After the extended-data fix Cafe ReMix moved, but Pokemon Quest (installed by our installer) still
failed twice (base copied, then "Corrupted data has been detected"). Differential dump of the raw 32-byte directory
entries of a content folder `<id>.nca/` written by our installer versus ones written by the console or by DBI:
- ours: a long-name entry before `.`, before `..` and before the part file `00` (a valid FAT directory has none for the
  dot entries), and the part file `00` with attribute 0x00;
- console/DBI: `.`, `..` and `00` as plain short entries, and `00` with the archive attribute (0x20).
The console reads such folders (games launch) but reports corrupted data when it deletes or moves them (the move
deletes the source after copying). Only the `<id>.nca` folders our installer created were affected (8 of 8 Quest
folders; every other folder on the card was clean; the hash folders and `Contents/registered` were fine).
Fix (`fatraw::normalize_nca_dirs`, run by every `set_archive_on_nca_dirs` caller: installs, firmware install,
card-health): rewrite the folder's first cluster with only the short entries (no long-name, no deleted entries) and
the archive attribute on the part files, then set the archive bit on the `.nca` folder. `repair-content-folders
--delta-out FILE` repairs cards installed by earlier versions. After the fix a full Quest (base + update + DLC,
installed by our installer, 10 content files) moved to the SD completely (all three storage records 4 -> 5, three
NAND database entries removed, ten USER files moved to the SD) with no error.

## Move apply (`move`, `move-repair`; core/mover.rs)

One engine, `mover::run`, makes an application live entirely on a destination storage. It is a state machine over what
exists, not a script: a fresh move, a rerun after a crash, a roll forward and a roll back are the same code. Per record
(base, update, extra content; in that order) it does the console's steps (Lab round 7 and the Quest/Cafe moves):
1. **Copy the content files** to the destination with the destination's encryption: console storage as the folder layout
   the console writes (`fatraw::normalize_nca_dirs`, archive bit), memory card as NAX0 (fresh key per file, archive bit
   set by the FAT ioctl). The ORIGINAL bytes are hashed while they are read; a mismatch with the content id refuses the
   file and leaves nothing on the destination. The copy is then read back and hashed again (`--fast` skips that) before
   anything on the source is touched. A file already complete on the destination is re-verified, never trusted.
2. **Add the destination's content list entry** (the same value, taken from the source database; the destination's own
   if the source entry is already gone).
3. **Flip the storage id** (4 console, 5 card) of the record in the ns record. The flip of the LAST record is one commit
   with the completion: the update-information field at header offset 0x10 is zeroed and the menu entry `/index` gets
   flag word `0xf`, its counter = the new header counter, the header counter rises by `records + 2`, the entry keeps
   position 0 (any other entry goes to position 1 like after a removal; unconfirmed, only affects menu order).
4. **Delete the source files** (the `.nca` folder; hash folders stay) that no other application's content list still
   names, then **remove the source content list entry**.
Tickets, the version list (0180), required versions (0045) and every other save are never touched.

Evidence for the completion numbers (capture diff `r5-quest-fixed-baseline` -> `r6-quest-moved`, Quest 3 records): flags
`0x1 -> 0xf`, entry counter 8865 -> 8873, header counter 8868 -> 8873, the ns record changes exactly the three storage
bytes (the update field was zero already: the game was never launched). Big Pharma (1 record, launched): `0x210 -> 0xf`,
8730 -> 8733. Both fit `header' = header + records + 2`, `entry counter = header'`, flag word replaced by `0xf`.
`mover::tests::replay` replays the Quest capture through the engine and compares the application record, the index
entries and counter, both content databases (byte for byte) and both file sets with the console's (ignored test, needs the captures; it passes, and it also passes with the power cut before each of the 29 mutations of that move).

**Interruption and recovery.** Every mutation is idempotent and preceded by a look at the actual state, so the power may
fail anywhere: before a source file is deleted a verified copy exists on the destination, so at every instant each file
is complete on at least one storage. Tests cut the power at every mutation of a three-record game in both directions
(including inside a copy, which leaves a half-size file) and check that nothing is lost, that running the move again
reaches the state of an uninterrupted move, and that running it towards the original storage puts everything back.
`move-repair` (`--choice`, formerly `--direction forward|back`) is that same engine started from a state `card-health` classed as half moved
(`forward` towards the storage the move was heading for, `back` towards where it came from; the plain names say where the game ends
up: for a record on the console with copies on the card `forward` is `keep-on-console` and `back` is `finish-move-to-card`); the console's own
interrupted moves (flag word 0xc, records flipped but the source not deleted, empty `.nca` folders) are finished the
same way: when only the source cleanup was missing and the menu flag still reads 0xc, finishing marks it `0xf`.

**Delta runs.** With `--delta-out` the console-storage side runs on the overlay (a delta file, nothing written to the
card); the memory card side is written straight to the mounted card folder. Because a delta is not applied yet, a move TO
the console storage must not delete the card's source files in that run (the content would exist only in the delta
file): the engine reports `source_cleanup_pending`, and the same command run again after `delta-apply`, without
`--delta-out`, deletes the card's files and list entries after verifying the console storage's copies. A move TO the
card needs no second run: its source work is console-side and is in the delta. A card image is only read when no delta is
asked for (writing is limited to plain image files, like `install`).

**Checks.** Before writing: the pre-flight consistency check (warnings about the moved application itself are expected in
a half-moved state and tolerated), a record on any storage other than 4 or 5 is refused, a record with no content list
entry on either storage is refused, a file missing on both storages is refused (nothing is changed for it), the main card
is refused, free space (the card also needs 0x4000 bytes per file for the NAX0 header). After: every record is listed on
the destination with its content list entry and the inventory shows no new warnings.

**Finish journal** (`core/finishjournal.rs`; not a console format). A move and the removal of a game stored on the
memory card both write the card's files directly, which a delta cannot cover, so each has a finish step that runs AFTER
the delta was applied (`move_finish`, `uninstall_finish`; both safe to repeat). Two things need a record:
* a removal's finish must know WHAT to delete from the card (title ids and content ids), and the console records that
  named them are gone by then, so the build writes them to `~/switch-sd-backups/finish-journal.json` first. The finish
  refuses while the console still lists the game, takes the titles out of the SD content database (`0124`) and deletes
  the content files no remaining database entry lists (`sdi::finish_sd_cleanup`; the emptied hash folders stay, as on
  the console). Nothing on the card is deleted at build time. This replaces the earlier build-time delete, which a
  delta's undo file could not bring back;
* once a finish ran, the old files are gone, so the undo file of that delta (kept only as the card writer's safety net)
  would restore records pointing at missing files. The journal stores a fingerprint of what each delta leaves on the
  card (a hash over the ranges: offset, length, NEW hash); an undo file has the same value over ITS OLD hashes, so it
  is recognised by the bytes it expects, not by name, and `apply_delta` refuses it in plain words.
There is no "undo move" machinery: moving the game back (the same engine, the other direction) is the undo of a move,
and a removal has no undo as a feature (protection is an NSP export first, verified, a confirmation naming the game, and
bulk selection).

**Export before removal** (`api::uninstall_bulk_build` with `export_first`). Each application to be removed is exported
with the NSP writer into `<export_dir>/<name> [<application id>]` (the whole application, or only the update / add-ons when
only those are removed), every content file hash-checked against its content id; then each package is re-read
(`nspfile::inspect`: no problems, the size that was written) and the titles found must include every title the removal
takes out. A failure deletes that export folder and stops before anything is removed.

**Card health.** An empty directory below `Contents/placehld` (what the console leaves after a move or install) is no
longer reported as an unfinished install; only placeholder FILES count.

**Proofs run (2026-11-27).** (A) the Quest capture replay (r5 -> r6) equals the console's records, index, both content
databases and both file sets, also with the power cut before each of its 29 mutations (ignored tests in
`core/mover/tests.rs`, `lab_replay_*`). (B) On a sparse copy of the test card's emuMMC partition and a scratch copy of its SD
folder: SD -> NAND, `nsp-export`, NAND -> SD, SD -> NAND, `nsp-export` again: the two 276,289,344-byte NSPs are byte
identical, `card-health` afterwards shows no half-moved game and no leftover; a delta run on the real card (read-only) leaves
the SD folder untouched and reports the pending card cleanup. (C) A game left half moved (card side written, delta not
applied) is repaired both ways: the direction that keeps the game on the console storage works on a read-only image and only
removes the card copies; the other direction finishes the move (3 flips, 10 files). In the real-image power-cut test
(`a_real_move_cut_at_every_step_*`, env `SWITCH_SD_MGR_MOVE_*`) mutations 1 to 3 were cut and both finished and undone
cleanly; the full run takes about two hours and was not completed. `card-health` reads copies on the card with the record on the
console as an SD -> NAND move that flipped (`forward` = keep on the console storage, `back` = to the card): the same
evidence also fits an unfinished NAND -> SD move, so the repair plan names both ends in words.

## Archived games (what the console keeps of a game that was uninstalled)

Read-only on the test card `SWITCHTEST` (2026-11-28, `installed-titles`, `nand-extract` of one system save, `save-ls`, `save-read`;
nothing written). The card lists 51 applications: 6 are installed and **45 are archived**. The owner's description is right: these are
the games the Home screen shows greyed out with a download icon ("needs to be downloaded"). They are not damaged.

**What the console keeps.** The application's **ns record** (`8000000000000040`, `/kvs/<id>.val`, and its `/index` entry) with all
its storage records (the base, the update, every add-on it ever had; Super Smash Bros. Ultimate keeps one record per add-on, more than
a hundred), its **tickets** (ES `80000000000000e1`, one per record in most cases; a few records have none), the **required version**
(`0045`) and the **version list** entry (`0180`), and a cached copy of the **name and picture** (next section). It keeps **no
content**: no content-database entry in `0121` (console storage) or `0124` (memory card), and no NCA files. The storage id of the
kept records is the one the game had (here 5, the memory card; a game that lived on the console keeps 4).

**The rule (`titles::App::is_archived`, shown as `archived: true` on every application in the inventory JSON).** A record is *hollow*
when it has no content and the content database of its storage, which was read, does not list it (`in_content_db == false`). An
application is archived when **every one of its records is hollow**. Checked against the 51 applications:

| Applications | Records | Result |
| --- | --- | --- |
| 45 | all hollow (no content, `in_content_db` false), 1 to 100+ records each, tickets present | archived |
| 5 | base (and update, add-ons) with content and listed in the content database | installed |
| 1 (No Man's Sky) | base installed on the console storage with content; its **update** (`0100853015e86800`, release 77) recorded on the memory card, hollow, ticket kept | **not archived** as a game: it runs. Its update is an **archived part** (below), not a problem |

A game that merely lost files is **not** archived: its content-database entry still lists the content (`contents` non-empty), so it
is not hollow. A record whose database could not be read (`in_content_db` null, for example an SD-stored title when the card was not
given) is never hollow, so nothing is called archived on a guess. An application with no records at all is not archived. An
installer that was interrupted after the ns record and before the content database leaves the same shape as an archived game (the
console cannot start it either); the files that may be left are then reported by card health as leftovers, never deleted by the
cleanup below.

**Archived parts (an uninstalled update or extra of a game that still runs).** The same pattern at record level: an update or add-on record that is hollow (no content, not in the content database of its storage) while the application has at least one record with content. The console keeps the record and the ticket, the game runs, and the Home screen offers to download that part again. `Record::is_hollow` is the one definition; every record in the inventory JSON carries `archived` (the record is hollow), and an application is archived exactly when all of its records are. Consequences, all derived from `is_hollow`: no `missing from the ... content database` warning for any hollow record; card health reports them once as the Info finding `archived_parts` (never `unlisted_games`, `games_on_other_card` or `records_disagree`); the metadata pass is unchanged (the base's Control gives the name). **Unchanged, still real problems:** a record that has content but is not listed (`in_content_db` false with contents), a game whose listed files are missing on the card (`broken_games`), and a record whose database could not be read (`in_content_db` null, never hollow). Install again: the planner treats a hollow record as absent, so a package of the update is a normal `add` (the writer reuses the ns record and the ticket, as it already does for an update that is installed again), and the library diff offers it. **Removing just the leftover entry of one part** reuses the existing partial-removal edit (the storage record leaves the ns record, the index entry moves, the required version is set to the highest remaining update) and was not extended: for a part stored on the memory card that edit is exactly what no lab has confirmed (labs 1 and 2 removed a DLC and an update on the console storage), so its steps are `lab_verified: false`, the writer refuses to run them without `unverified_ok`, and the GUI holds the button back with a plain refusal until a lab proves it. A move of a game that has a hollow record is not changed here: after an interrupted move the flipped records look hollow too, and a move must stay runnable again.

**The old messages.** The 45 archived applications used to read "the application has no Control content registered" (the
metadata pass) and "missing from the sd card content database" (224 inventory warnings). For an archived application the metadata
pass now reports no problem, and the inventory drops those warnings (expected, not a disagreement).

**Names and pictures of archived games: found, in the console's own cache.** The system save `8000000000000041` (the "application
view cache", 270 MB on this card) holds `/cache0/<key>.val` and `/cache1/<key>.val`. The key is 20 bytes written as 40 hex digits: the
application id (little endian, 8 bytes), the version (little endian u32; the application's newest cached release comes with the
highest) and the language tag `en-US` padded with zeros. A `cache0` value is the **whole 0x4000-byte NACP followed by the 256x256 icon
JPEG**, what the game's Control content holds (for ASTRONEER, Pokemon Quest and Big Pharma, installed games, the JPEG is
byte-identical to the icon read from the Control NCA); a `cache1` value is the same NACP with a 174x174 re-encoded icon. **All 45 archived applications have a `cache0`
entry, with a name filled in and a picture: 45 of 45 names and 45 of 45 pictures were read.** `parse_nacp`, `best_entry` and the icon cache are reused unchanged (`core/titleinfo.rs`,
`read_console_cache`). The cache is only a cache: the console fills it when the game is shown and drops entries when an install
or update replaces them (lab round 4), so an archived game may have none; the app then shows a plain stand-in built from the
title id ("Game 0100...A000"), never a title list, and never fetches anything. Reading the save costs one extra read of 270 MB, only
when the card has archived games.

**What a cleanup removes and keeps.** "Remove the leftover entry" takes one application out of the console's list: its ns record
file and its `/index` entry (the whole-application step of the uninstall labs 3 and 4: the record file is deleted, the entry is
removed, the header counter rises by 3). The cleanup **does not touch**: the content databases (nothing to remove), content files
(none), tickets (always kept, whatever `keep_tickets` says), the version list, the required versions, the view cache, and the user
save data (the code never writes to a save). So "your saved progress is kept" is true of this tool: it never goes near it. That the
console's own "archive" keeps save data is Nintendo's documented behaviour and is **not** something these readers can show (the
save data index is not read, docs/PRODUCT_DESIGN.md section 10). It is applied as one edit of the ns save for any number of games
(`installer::apply_archived_cleanup`), with the usual pre- and post-flight checks and an old-bytes check that each record file still
lists exactly the titles the plan named. **Not yet run on a console**: the end state of each game equals the proven whole-application
removal, but no lab has removed an archived entry (with a patch and add-ons) and looked at the Home screen afterwards.

**Installing an archived game again.** The plan treats an archived application as not installed (`installplan`, the library diff), so
a package of it is a normal add; the writer already reuses an existing ns record (it appends or replaces the storage records) and the
existing ticket. A move is refused for an archived game (nothing to move). Not yet run on a console.

**Installing an archived part again, found on the test card (2026-12-20): the storage of the entry matters.** No Man's Sky on the test card
runs from the console storage, and its update (`0100853015e86800`, release 77) is an archived part whose entry is on the memory card
(`storage` `sd card`, `in_content_db` false, ticket slot kept). A plan onto the console storage (`to_sd` false) read only the console's
content list, so the memory card's entries had `in_content_db` null (never hollow) and the update looked installed at the same version:
action `skip`, 0 bytes, no refusal, and the build refused with a bare "nothing to install". Now (`api::install_inventory`) a plan or build
onto the console storage reads the memory card's content list too when the card is mounted, so the entry is hollow and the package is an
`add` with `restores_archived: true` and `entry_storage: "card"`. Where the files go is the caller's choice (`to_sd`): the library
selection and the library plan send an archived part to the storage its entry is on (`CardApp.hollow`, `InstalledApp.hollow`), which
keeps the entry in place (the writer's `upsert` rewrites the same storage record, `es_install` overwrites the ticket's own slot, `vlist_set`
and `req_set` set the same version). Sending it to the other storage is allowed and the plan says "the entry moves from the memory card to
the console storage" (the storage record flips, as a move does). Content already registered on the *other* storage is no longer counted as
already there (a file on the memory card is not a file on the console storage), so it is copied. A title whose entry is on a storage whose
content list could not be read is skipped with a warning, and a plan with nothing to write carries `nothing_to_install` with the
titles named. **Proven on a generated card (unit tests of the planner, the library and the selection), not yet on a console:** no lab has
brought an archived update back and looked at the Home screen; the app-record counter byte at 0x72 goes up by one for an update that is
added again (the same as any added update; a reinstall keeps it), which is UNCONFIRMED like the rest of that byte.

## Names of extras (DLC): what the card does and does not know (`core/titlenames.rs`)

**The card stores no names for extra content.** A game's name, publisher and icon come from its Control NCA (or, for an archived game, the console's cache); an
add-on has none: its content meta lists data content only, and the store's names ("Expansion Pass", "Costume Set 3") are store data. So the app cannot read a DLC name
from a card, and it never invents one. What it *can* show for an extra, all read-only:

* **The record**, one per extra in `inventory.apps[].records[]` (`kind: "add-on"`): `title_id`, `version`, `storage`, `contents[]` (sizes), `in_content_db`, `ticket`. A
  game on the test card has 99 of them, others 5 and 8. The `archived` (hollow) rule of "Archived games" applies to each.
* **The id layout (confirmed on the test card's captures, `installed-titles --image card:SWITCHTEST`).** An add-on of application `0100XXXXXXXXY000` has the id
  `0100XXXXXXXX(Y+1)NNN`: it sits in the *next* `0x1000` block and `NNN` (the low 12 bits) is its index (`...b001`, `...b002`, ...). The same rule is used by the library
  index when a package's meta has no related id (`application_id_from_meta: false`). The app uses `NNN` as the extra's number when every extra of the game follows the
  layout with distinct, non-zero indexes, and the position in id order otherwise (`titlenames::describe`). Unverified: whether a publisher ever skips indexes or uses
  a different block (the fallback exists for that).
* **A version of `65536`** is release 1 (`version >> 16`), the same encoding as updates.
* **A name, from a source outside the card**, in this order: (1) the optional public title list `blawar/titledb`'s `US.en.json` (MIT; entries `{ "id": "01005D100807B001",
  "name": ..., "nsuId": ... }` keyed by the shop's id; about 90 MB of JSON, 26 MB gzipped, checked 2026-11-28 on `raw.githubusercontent.com`, no rate limit like the GitHub API's
  60 requests an hour). It is fetched only on request, as one conditional request, reduced to `id -> name` and cached for three days (`title-names.json` in the cache folder). It
  is one whole public file: nothing about a card, a title or a person is sent. (2) A library file name: a scanned package that holds exactly one title, an add-on, lends its
  file name without bracketed tags (`Game - Expansion Pass [01005D100807B001][v0].nsp` is "Game - Expansion Pass"); a package with several titles names none, because a
  file name cannot say which part is which. (3) Otherwise no name: the stand-in `Extra 3 (…b003)`.
* **Not verified against real hardware or the real list here:** that titledb has a name for every DLC id of the test card's games (shop data is incomplete and some entries
  carry the game's name), and the size and speed of the first download on a slow connection.

## Reading the card: versions, the card's own records and the online facts (`core/cardfacts.rs`, `cardrecord.rs`, `careonline.rs`)

Everything here is **read only**. The byte layouts were **verified on 2026-11-28 against a real card's files** (the file copy under
`scratch/ws-rcm/SD` and the two mounted cards `SWITCHTEST` and `SWITCH SD`, read, never written); the unit tests replay the real
bytes as hex. Nothing printed or kept a key.

**`atmosphere/package3` (Atmosphere).** The first 64 bytes are enough. Magic `PK31` at 0x00 (a file without it is "unknown layout",
never guessed). Three little-endian words, each `major << 24 | minor << 16 | micro << 8 | 0`:

| Offset | Field | Real bytes | Reads as |
| --- | --- | --- | --- |
| 0x34 | newest firmware it supports | `00 00 05 17` | 23.5.0 |
| 0x38 | Atmosphere release | `00 02 0c 01` | 1.12.2 |
| 0x3C | first eight hex digits of the git commit | `03 37 3f 4e` | `4e3f3703` (the release is `master-4e3f37038`) |

The two mounted cards and the file copy all gave 1.12.2 supporting 23.5.0 (the three `package3` files are byte-identical in their first 64 bytes). The reader refuses a header whose supported
firmware has a major outside 1..99 or whose release is 0.0.0 (`implausible`).

**Hekate's version block.** Hekate stamps its payload with `ICTC` followed by three ASCII digits (`'0' + number`, so a minor of 10 is the character `:`) and a release byte, at **0x118** (`PATCHED_RELOC_SZ 0x94 + sizeof(boot_cfg_t)` in the Hekate source). Real bytes
`49 43 54 43 36 35 35 31` = `ICTC6551` = Hekate **6.5.5**. `bootloader/update.bin` and `hekate_ctcaer_6.5.5.bin` are byte-identical
on the real cards. The reader looks at `bootloader/update.bin` first, then each root `hekate_ctcaer_*.bin`; a payload whose block is not
at 0x118 is searched for in its first KiB; a file name is only a hint, reported as `read_from: "file_name"`. More than one version (or more
than one payload in the root) is `stale_payloads`.

**The firmware folder.** `firmware/` at the card root (the folder Daybreak installs from): the real `SWITCH SD` holds 238 `.nca` files
(the system update's content), `SWITCHTEST` has none. The care status counts files and bytes without opening them; reading the version
inside needs the console keys (`nand::read_firmware_from_folder`, only with `deep`).

**Themes and background modules.** Home Menu themes are the folders of `atmosphere/contents` for system applet ids that carry mod
folders (`core/contents.rs`); a theme switched off by this app lives in `atmosphere/contents_quarantine`. The theme update-detection module
is title id `00FF007468656D65`. Signature patches are static (`atmosphere/exefs_patches`, `atmosphere/kip_patches`, `bootloader/patches.ini`)
or the sys-patch module (title id `420000000000000B`); both together is flagged. No patch carries a version, so none is reported.

**The Homebrew App Store's records (libget).** The folder is **`switch/.get`** (seen on the real `SWITCH SD` card: `repos.json` with
`{"repos":[{"name","url","type","enabled"}]}`, an empty `packages/`, `tmp/`). A package record is `switch/.get/packages/<name>/info.json`
(the package's `title`, `version`, `category`, `license`, ... as the store's `repo.json` entry) and `manifest.install` (one `U: path` or
`G: path` per line: `U` replaced on every update, `G` kept). **Unverified:** the record layout inside `packages/`, because the real card has
no installs; it follows libget's public description and the CDN's own `info.json` and `manifest.install`. A root `.get` folder is also
tried (unverified).

**This app's record on the card: `switch/switch-sd-mgr/installed.json` (version 1; written by `care_apply` since phase 3, as one more journaled file).**

```json
{ "version": 1, "tool": "switch-sd-mgr 7.1.0",
  "items": {
    "atmosphere": { "origin": { "kind": "github", "repo": "Atmosphere-NX/Atmosphere" },
      "version": "1.12.2", "installed_at": "2026-11-28T18:02:11Z",
      "asset": { "name": "atmosphere-1.12.2-....zip", "sha256": "..." },
      "files": [ { "path": "atmosphere/package3", "sha256": "...", "mode": "U" } ], "left_alone": false } } }
```

`origin.kind` is `builtin`, `appstore`, `github` or `file`; `mode` is `U` or `G` as in libget; `left_alone` keeps an item out of every plan. Rules
the reader enforces: at most 4 MiB and 5000 items; unknown fields are ignored (a newer program may add some); a `version` above 1 is
`newer_format` and is not interpreted; a file path that is absolute, has `..`, an empty part or a drive is dropped and counted in `problems`
(so a later uninstall can never be pointed outside the card). The location and basic write/undo behavior were confirmed on `SWITCHTEST` in the 2026-11-29 care-writer labs. The example below describes the record shape, not a production install. Written pretty-printed with a closing newline; `tool` is `switch-sd-mgr <version>`; each item's `files` are the files the update put there with their final SHA-256 and mode (`G` for the person's own settings that were written once); `asset` carries the downloaded archive's SHA-256 (and the store's MD5 for a store package); an item the update did not touch is kept as it was, with `left_alone`.


**The care journal, the run record and the staged update (phase 3; add/replace/verify/undo behavior proven on real FAT on 2026-11-29; large updates and console boot remain open).**

* *Staged update* (`<cache>/care/stage/<plan hash>/stage.json` and `files/<card path>`): `{ version: 1, plan_hash, card: { label, size_bytes, model }, created_at, ops, bytes_new, bytes_needed, notes, steps,
  stage_hash }`. `ops` are `{ "op": "put", path, item, stage_file, new: { sha256, size }, old: { sha256, size } | null, mode: "U"|"G" }`, `{ "op": "remove", path, item, old, reason }` (only a file the install
  record proves old), `{ "op": "remove_dir", path, item, reason, holds: [path] }` (an EMPTY folder a card tidy-up removes, 2026-12-23: `holds` is everything inside it that the same run removes first, files and
  folders, below the card root; the folder is only removed when it holds nothing else at plan time, at apply time and right before the removal, and only a folder the writer's own allow-list names:
  `emuMMC/<x>/Nintendo*/Contents/registered/<8 hex digits>` and anything at or below `atmosphere/exefs_patches` or `atmosphere/kip_patches`; never the card root, a top-level system folder, `Nintendo/`,
  `Contents/registered` itself or `switch/`) and `{ "op": "quarantine", title_id, name, tree }` (a Home Menu theme: `tree` is the hash of the folder's listing). `path` uses the card's own spelling of every part that exists (FAT ignores case:
  `Switch/App/APP.NRO` is `switch/app/app.nro`); names over 255 characters are refused; `Nintendo/` and `emuMMC/` are never named. `bytes_needed` = growth + the largest file + 4 MiB. `stage_hash` is the SHA-256 of
  the canonical list, so an edited stage is not used.
* *Run record* (on this computer, `~/switch-sd-backups/care/<run>/run.json`, the undo record; `version` is 2 for a run that removes folders (a `remove_dir` operation, undone by making the empty folder again) and 1 for every other run, so a run record of this app still opens in an older build unless it removed folders, which an older build refuses as "written by a newer version of this app" rather than undoing wrongly): `{ version: 1, run, plan_hash, card, state, started_at, finished_at, ops: [{ op, readonly }], new_dirs, stage_hash, steps }`.
  `run` is `YYYYMMDD-HHMMSS-<first 8 of the plan hash>`. `state`: `applying` (before the first write, and while it runs), `applied`, `rolled_back` (a handled error put the card back, or a stopped run was put back),
  `rollback_failed`, `undoing` (an undo stopped half way), `undone`. The old bytes of every replaced or removed file are `blobs/<operation number>`, hash-checked when saved and again before they are used.
* *Journal* (on the card, only while a run is in progress or was stopped: `switch/switch-sd-mgr/journal/<run>.jsonl`, one JSON object per line, flushed after every line): `{"t":"start","run","plan_hash","at",
  "stage_hash","ops","card","new_dirs"}`, then `{"t":"saved","i","path","sha256"}` per saved file, `{"t":"phase","name":"writing"}`, `{"t":"done","i"}` per operation, `{"t":"resume","at"}` when a stopped run is
  finished, and `{"t":"phase","name":"applied","at"}` at the end; the finished journal is copied to the run's folder as `journal.jsonl` and removed from the card, with `switch/switch-sd-mgr/tmp/<run>/`.
* *Order of one run:* the card must match the stage (every file's old hash, no file that was not there, the theme folders' listings, the card's identity, room for `bytes_needed`) or nothing is written; the run record is
  saved; the journal is created; every replaced or removed file is copied and checked; the missing folders are made; then, per operation in the staged order, a file is written to `tmp/<run>/<n>.part`, flushed,
  checked against its hash and renamed into place (a theme is moved to `atmosphere/contents_quarantine/<title id>`, nothing deleted); the record file is last. **The state of an operation is read from the card by hash,
  never from the journal alone**, so a re-run after a kill finishes exactly the unfinished operations and an undo of a half done run puts back exactly the finished ones. A file whose bytes are neither the old nor the new
  ones stops both (the card moved on): they name the file and write nothing.
* *Not written:* libget's own records. The expected layout (`switch/.get/packages/<name>/info.json` and `manifest.install`, with the store's `U:`/`G:` lines) is still unverified against a card that has installs,
  so the care apply writes only `installed.json` and leaves the libget records as a follow-up once a lab on `SWITCHTEST` confirms them (a store package's own `manifest.install` is read for its `U`/`G` modes).

**Online facts (`careonline.rs`).** Only through the approved-host downloader (HTTPS, fixed host list; `yls8.mtheall.com` was added for the
feed), as conditional requests (`If-None-Match` and `If-Modified-Since` from the cached copy; a 304 keeps it) and only on a refresh; without one the cache
is read and its age said. A fresh answer that cannot be understood is not cached.

* **NinUpdates feed** `https://yls8.mtheall.com/ninupdates/feed.php` (RSS 2.0, checked 2026-11-28): one `<item>` per update **and per console**,
  titled `Switch 23.5.0` and `Switch 2 23.5.0` (`sys=hac` and `sys=bee` in the link), `pubDate` RFC 2822 (`Tue, 10 Nov 2026 01:05:07 +0000`),
  only the most recent few. The feed sent no `ETag` or `Last-Modified`. The reader takes the highest item whose title is exactly `Switch` and a
  version, so a `Switch 2` item is never mistaken for it.
* **Atmosphere's support**, at the release tag on `raw.githubusercontent.com`: `libraries/libvapours/include/vapours/ams/ams_api_version.h`
  (`ATMOSPHERE_RELEASE_VERSION_MAJOR/MINOR/MICRO` and `ATMOSPHERE_SUPPORTED_HOS_VERSION_MAJOR/MINOR/MICRO`, the numbers `package3` carries)
  and `ams_target_firmware.h` (`ATMOSPHERE_TARGET_FIRMWARE_CURRENT ATMOSPHERE_TARGET_FIRMWARE_23_5_0`). If the two differ the lower is used and the
  result says so; with neither, the release notes' highest firmware-looking version is the fallback (`read_from: "release_notes"`). A file at a tag is
  never asked for again once cached.
* **Hekate's support**: the line `### Latest HOS supported: 23.5.0` of each release's notes (strict: a release without it has no answer).
* **The firmware source**: the stable releases of `THZoria/NX_Firmware` (assets `Firmware.<version>.zip` with the `digest` GitHub computed). The
  repository's own file tree also holds `prod.keys`, `PRODINFO.bin` and `certificat.pem`: any name that is or looks like a key file or console
  dump is filtered out of every listing and is never downloaded (`firmware::is_key_file_name`). Nothing is downloaded by the care commands.

## Phase 2 sources (2026-11-28): the catalogue, GitHub's release feed and the NRO icon

- **Homebrew App Store `repo.json`** (`https://switch.cdn.fortheusers.org/repo.json`, mirror `https://switchbru.com/appstore/repo.json`): an object with `packages`, each with `name`, `title`, `author`, `category`, `version` (free text: a date, `1.0b`, `n/a`), `license`, `description`, `url` (project page), `binary` (the main file below the card root, with a leading `/`), `md5`, `filesize`, `updated` (`12/11/2026`), `app_dls`. The reader (`core/catalog.rs`) keeps only a package with a safe name (letters, digits, `-`, `_`, `.`) and a version, reads numbers given as text or text given as numbers, and drops `details` and `changelog`. The icon of a package is `/packages/<name>/icon.png`.
- **GitHub `releases.atom`** (`https://github.com/<owner>/<repo>/releases.atom`): Atom entries with `<updated>`, a `<link>` whose address contains `/releases/tag/<tag>` and `<content type="html">` holding the release notes as escaped HTML. The tag is read from the link, the notes by unescaping and dropping tags (the line "Latest HOS supported" of Hekate's notes survives). The feed cannot say which release is a pre-release, so only tags that are plain versions are used. It is not part of the API's 60 requests an hour.
- **Rate limits:** HTTP 429, or 403 with `X-RateLimit-Remaining: 0` or a `Retry-After`; `Retry-After` is seconds or an HTTP date, `X-RateLimit-Reset` is epoch seconds.
- **NRO icon and NACP:** an `.nro` or `.ovl` has `NRO0` at 0x10 and its size at 0x18; at that size an `ASET` header (0x38 bytes) gives the icon (offset 0x08, size 0x10, relative to the ASET) and the NACP (offset 0x18, size 0x20). The first non-empty language entry of the NACP (0x300 bytes: 0x200 name, 0x100 author) is the title; the display version is the 16 bytes at 0x3060. The icon is a JPEG in practice. Unverified against a card file in this phase (synthetic files in the tests).

## Content-proven currency and the person's files (2026-11-28, from the first read-only lab run on SWITCHTEST)

- A program's own version label (an NRO's NACP, an overlay's string) is not a reliable version: Ultrahand's `Ultrahand-Reload.nro` carries 1.0.1 while its package and `ovlmenu.ovl` are 2.5.x, byte for byte what the package ships. The store and the file may also count in different schemes (ezRemote: the store says `1.14`, the file `1.0.14`). Only the files, by SHA-256, say whether a card has the newest package.
- Ultrahand's package puts `switch/.overlays/ovlmenu.ovl`, `switch/Ultrahand-Reload/Ultrahand-Reload.nro` and its `config/ultrahand/...` files on the card; the nro and the ovl are one app.
- Settings files the person edits (`config/ultrahand/themes/ultra*.ini`, any `*.ini`, `*.json`, `*.cfg`, `*.conf`, `*.txt`, `config/**`, `G`-mode files) differ from a package's defaults by design; an update keeps them unless the install record proves they were never changed.
- Two version strings that cannot be ordered (`1.0.14` and `1.14`: different segment counts, the shared prefix differs) are `different`, never `behind`.
- The package file lists the plan learns are kept in `care-packages.json` (cache folder), key `id@version`, each file `{ path, sha256, size, mode }`.
- Two builds can share one title id folder: WerWolv's `nx-ovlloader` (the store's "Overlay Loader" 1.0.7) and ppkantorski's `nx-ovlloader+` (what Ultrahand 2.5.x needs) both live at `atmosphere/contents/420000000007E51A/`. A sysmodule's exefs/NPDM title and version are not a trusted version, so a differing sysmodule file is never replaced on a path match alone.
- Store zip layout, as the engine unpacks it (checked on Tegra Explorer 4.2.0, 2026-11-28): the archive root holds the program (`TegraExplorer.bin`), `manifest.install` (`U: TegraExplorer.bin`; `G:` marks a file written once and kept) and `info.json`; a root `.bin`, `.nro`, `.ovl` or `.kip` is allowed at the card's top level, `info.json` and other root files are skipped. A package that installs under `switch/` ships `switch/<app>/...` paths.

## Firmware: the release archive and the firmware folder (2026-11-30, phase 6; archive layout read from the real 23.5.0 release, placement not yet run on a real card)

- **The release.** `THZoria/NX_Firmware` publishes one stable release per system version, tagged `23.5.0`, with one asset `Firmware.23.5.0.zip` (340,474,472 bytes) and, in GitHub's API answer, `digest: "sha256:b54b3cb28d36acfd6f5a09c3ec9fa7043fcfab7d459738f2efcc1062ea1c14bd"` and `size` for it. The asset URL redirects from `github.com` to `release-assets.githubusercontent.com`, which the approved-host downloader accepts (a `githubusercontent.com` host). The server answers `Accept-Ranges: bytes` for an explicit range (`bytes=a-b`) and refuses a suffix range (`bytes=-n`, HTTP 501); the download itself is one streamed request written to a temporary name and renamed (no ranged resume is built).
- **The archive.** Read from the zip's central directory by a ranged request (no full download): **238 entries at the top level, no folders, all stored (not compressed)**, uncompressed total 340,438,016 bytes; **121 are `<32 hex>.cnmt.nca` (content metas) and 117 are `<32 hex>.nca`**; the unix attribute type bits are zero (`?rw-------`, MS-DOS style), so the reader only refuses a type that is set and is not a plain file. There is no key file, certificate, `PRODINFO` or text file in it.
- **Every NCA is named by the start of its own SHA-256.** Checked on one content meta of the real release (`feff67c18c16d6ab46a42dc205a6b874.cnmt.nca`, 3,584 bytes, fetched by range): the SHA-256 of its bytes begins with the 32 hex characters of its name. The engine therefore checks, for every file, that its SHA-256 starts with its name; a file that does not is `content_mismatch` and the whole release is refused. (This is the same rule `fwinstall` applies to the firmware package it installs into an emuMMC.)
- **What the engine accepts** (`core/carefirmware.rs`): only `<32 hex>.nca` and `<32 hex>.cnmt.nca`, any case on read (the name on the card is lower case), 20 to 2000 entries, at least one `.cnmt.nca`, at most 2 GB unpacked, no entry that is a folder, link, special file, password protected or empty, no name twice (names that differ only by case are one name on FAT), no path with `..`, a leading `/` or `\`, a `:` or a NUL, and no name that `firmware::is_key_file_name` calls key-like (`*keys*`, `*prodinfo*`, `*certificat*`, `*biskey*`, `*tsec*`, `*.pem`, `*.key`) anywhere in the archive, which is refused whole.
- **The card layout.** Files go to `firmware/<id>.nca` and `firmware/<id>.cnmt.nca` at the top of the folder (the card's own spelling of `firmware` is kept; FAT is case-insensitive), the folder Daybreak installs from: put the update's NCAs in a folder on the card, start Daybreak from the homebrew menu, choose Install, pick the folder, keep **Preserve settings** on, and choose **Install (FAT32 + exFAT)** (the wording of Daybreak's own screens; unverified here, which is why the plan states the steps in plain words and the lab leaves the console step to the owner). `.nca` files already in `firmware/` that the new set does not contain are removed after their bytes are saved to `~/switch-sd-backups/care/<run>/blobs/<n>` (an older set must not sit beside the new one, because Daybreak reads every content meta in the folder); a file with the same name and other bytes is replaced the same way; any other file or folder in `firmware/` is never touched. Nothing is placed anywhere else, no emuMMC is assumed, and `Nintendo/` is never touched.
- **The record.** `switch/switch-sd-mgr/installed.json` gets the item `system_software` with `version` (`23.5.0`), `origin: { kind: "github", repo: "THZoria/NX_Firmware", name: "Firmware.23.5.0.zip" }`, `asset.sha256` (the archive's) and one `{ path, sha256, mode: "U" }` per file placed (about 240 files, 35 KB of JSON, well under the record's 4 MB limit). `is_placed` uses it: a release is "already placed" only when the record's version equals it, every recorded file is on the card with the recorded hash, and no other `.nca` is in the folder.
- **Writing.** Each file is streamed (256 KB chunks) from the archive to the staging folder on this computer, hashed as it goes, then copied to `switch/switch-sd-mgr/tmp/<run>/<n>.part` on the card, flushed, **read back and hashed from the card**, and renamed into place by the care writer; the journal, the saved old files, the old-bytes check and the exact undo are the care writer's (section "The care journal and run record"). Disk needs: the archive (340 MB) and the unpacked files (340 MB) stay on this computer in the cache (`downloads/`, `stage/`), plus the saved old set in `~/switch-sd-backups` when one is replaced.
- **Not yet proven on hardware:** the real placement on `SWITCHTEST` (time to write 238 files and 340 MB to a real card, the FAT behaviour of the temporary name and rename for files this size, the readback going through the operating system's cache and not the card's cells), and Daybreak accepting the folder.


## emuMMC firmware written through the delta writer (2026-12-01, built; not yet run on a card)

What the delta of `emummc_firmware` contains, and what it is derived from. Nothing below was observed on a card by this session: it follows from the proven image-copy install (docs/TOOLKIT_ROADMAP.md stages 1 to 5) and from the delta format.

* **Window.** A partition-based emuMMC (Hekate) has BOOT0 at the `sector` of `emummc.ini`, BOOT1 4 MiB after it and the GPP 8 MiB after it (`nand::emummc_gpp_offset`), all inside the card's type 0xE0 partition. The overlay window of the build is BOOT0 (`base - 8 MiB`) to the end of the GPP, which lies inside the partition window the card writer enforces (`delta-apply` takes its window from the partition table it reads, never from the delta). The install changes: package1 in BOOT0 (+0x100000, +0x140000) and BOOT1 (+0x0, +0x40000); package2 at +0x4000 of the four BCPKG2 partitions; the new NCAs (archive-bit directories) and the removed ones in `Contents/registered` of SYSTEM; the content database save `8000000000000120`. The BCT slots are not written (Hekate does not use them to boot an emuMMC).
* **Which boot image packages (discovery).** A firmware ships boot image packages for both start-up variants (`0819`/`081a` and `081b`/`081c`); which pair an emuMMC uses is taken from the emuMMC: the `nx/package2` of each registered candidate (found through the content database and `Contents/registered`) is compared byte for byte with the package2 at +0x4000 of `BCPKG2-1-Normal-Main` (and `BCPKG2-3-SafeMode-Main` for the safe-mode pair). Exactly one match per partition is accepted; none or several is refused as `boot_unproven`. This does not depend on the remembered mapping of the title ids to Erista and Mariko, which stays unverified. Not yet checked against a real image: that an emuMMC left by Hekate from a console dump always has its boot image packages registered (if it does not, the install is refused and the Daybreak route is the answer).
* **Undo.** The writer saves the original bytes of every range of the delta before it writes (`~/switch-sd-backups/deltas/undo-*`); applying that file (`delta-undo`) restores the emuMMC exactly, and refuses when the emuMMC changed since (for example after the console booted it).

## A file-based emuMMC (Hekate), read from the owner's second card (2026-12-01, read-only: `ls`, `stat` and `emummc.ini`; the NAND itself was not read, its BIS keys belong to another console)

Observed on the memory card's FAT32 partition (label `SWITCH2`, 256 GB card, `vfat`):

* `emuMMC/emummc.ini` (102 bytes): `[emummc]`, `enabled=1`, `sector=0x0`, `path=emuMMC/SD00`, `id=0x30304453`, `nintendo_path=emuMMC/SD00/Nintendo`. The sector is 0 because there is no partition; the id is the ASCII of the folder name (`SD00`) as a little-endian word.
* `emuMMC/SD00/file_based`: an empty marker (0 bytes). A partition-based emuMMC has `raw_based` (4 bytes: the start sector as a little-endian word, 0x03a30000 on the test card) in its folder instead; this app decides the layout from these markers and the ini, not from the folder name.
* `emuMMC/SD00/eMMC/`, 10 files, no others: `BOOT0` 4194304 bytes, `BOOT1` 4194304 bytes, `00` to `06` 4261412864 bytes each (0xFE000000, 4064 MiB) and `07` 1438646272 bytes. The seven full parts and the short last part add up to 31268536320 bytes (0x747C00000), the size of the console's raw GPP (29.12 GiB).
* The part size is the length of `00`; every part but the last has it and the last is shorter. The numbered parts are one GPP stream cut in order (`00` first). Nothing in the layout depends on 0xFE000000, so the reader takes the size from `00`.
* `emuMMC/SD00/Nintendo` does NOT exist on this card (the ini names it, but a card whose games all live on the console's storage never made one), while a `Nintendo` folder with `Album`, `Contents` and `save` sits at the card's root: that one belongs to the console's own storage (SysNAND). So an emuMMC must never fall back to the root `Nintendo` folder; the declared path is the only pairing (`docs/DESIGN_SD_CARE.md` section 31).
* A file-based emuMMC's logical storage, as this app reads it, is BOOT0, BOOT1 and then the joined parts: the same 8 MiB before the GPP as a partition-based emuMMC at sector 0, so the GPP is at byte 8388608 (`nandstore::GPP_OFFSET`). A partition image of a partition-based emuMMC has 16 MiB of reserved space before BOOT0, which a file-based emuMMC has no counterpart for; the restore reads the image 16 MiB in.
* The files are pre-allocated, so a write of the same bytes in place never changes the card's file allocation (what makes a patch through the normal mount safe); Hekate rewrites them only when it makes or copies the emuMMC.

Nothing about the contents of this NAND (the firmware version, the games) was read: that needs this console's own BIS keys, which are not the keys on this computer. `nand-info --sd` with the test console's `prod.keys` correctly says SYSTEM is "not a readable FAT volume" for it.

## Hekate's boot menu files: `bootloader/hekate_ipl.ini` and `bootloader/ini/*.ini` (2026-12-01, `core/bootini.rs`, `core/bootmenu.rs`)

What was checked against Hekate's own README and the loader's source (`bootloader/main.c`, read from the public repository on 2026-12-01) and against the real `hekate_ipl.ini` of the test card (read only).
**Not proven on a console:** nothing was booted; how Hekate acts on a changed menu is taken from its documentation and source, not from a run.

* **Shape.** `[config]` (compared with `strcmp`, so exactly `config`) holds the loader's settings; every other `[Name]` is a boot entry; `{text}` is a caption (a label shown between entries, not selectable, not counted); `#` starts a comment (the README lists no other marker; the reader here also keeps a line starting `;` as a comment); `key=value` lines belong to the section above them. A blank line is cosmetic.
* **Settings read by the app:** `autoboot` (0 off, otherwise the number of the entry to start: counted from 1 over the non-`config` entries, captions and comments not counted; the source compares `h_cfg.autoboot == boot_entry_id` over `INI_CHOICE` entries), `autoboot_list` (0: the number counts entries of `hekate_ipl.ini`; 1: it counts entries of the `bootloader/ini` folder, files in ASCII order, each file's entries in order), `bootwait` (seconds to wait for the volume-down button; 0 disables the menu and the boot logo, so the app never writes it; the source resets a value above 20 to 3, so the app allows 1 to 20). The README also lists `backlight`, `autohosoff`, `autonogc`, `updater2p`, `noticker`, `bootprotect`: the app keeps them as they are.
* **Entry keys** (README): `pkg3={file}` (package3 parts for Atmosphere; `fss0` is the deprecated name), `kip1={file or folder/*}`, `emummcforce=1` (forces the emuMMC; an error when `emummc.ini` is disabled or missing), `emummc_force_disable=1` (switches the emuMMC off), `stock=1` (original firmware, no CFW kernel patching; it needs `emummc_force_disable=1` when an emuMMC is enabled), `payload={file}` (other keys are ignored), `icon={file}` (else Nyx looks for a bmp named like the entry in `bootloader/res`), `logopath`, `id` (at most 7 characters), `bootwait` (per entry). The README does not list `atmosphere=1`; the owner's own entries carry it, so the templates write it, and the entry kind never depends on it.
* **`bootloader/ini/*.ini`:** extra boot entries, shown under "More configs", with autoboot supported through `autoboot_list=1`.
* **Duplicate keys.** Hekate reads the lines in order, so the last one wins; an edit changes the last occurrence and keeps the others.
* **The real test-card file** is a single file with MIXED line endings: CRLF in the settings and the first entry, LF in an entry added by hand (`cat -A` shows `^M$` on some lines and `$` on others), two entries (`[CFW - emuMMC]` with `emummcforce=1`, `[CFW - SysNAND]` with `emummc_force_disable=1`), each with a `{caption}` line above it, and `autoboot=0`. The reader therefore keeps every line's own ending, and a new entry takes the ending of the line before it.
* **What an edit may change.** A plan changes only the lines it is about (a value, a name, a caption, an `autoboot` number, an appended entry, a removed entry's own lines, two blocks swapped); every other byte stays. A file with no final newline keeps none when an entry is appended. A BOM stays where it was. A file that is not UTF-8 text is never changed. Verified by `line_diff` at plan time and again after the write.

## Hekate's files and their versions (2026-12-02, read only from the owner's card SWITCH2; releases compared by SHA-256)

What was checked: every file of `bootloader/` and both payload copies of SWITCH2 against the release zips of CTCaer/hekate v6.1.1 to v6.5.5 (downloaded to a scratch folder, hashed, never put on a card), and Hekate's loader (`bootloader/main.c`, read from the public repository). Nothing was written to the card.

* **Payload version stamp** (as before): `ICTC` and three ASCII digits at 0x118 (`ICTC6551`: 6.5.5; the fourth byte is a release flag). Present in `bootloader/update.bin`, `hekate_ctcaer_<version>.bin` and a Hekate copy of `atmosphere/reboot_payload.bin`.
* **Nyx version stamp:** four ASCII bytes at 0x9C of `bootloader/sys/nyx.bin`, `major`, `minor`, `hotfix` and a release byte (`NYX_VER_OFF` in `main.c`): `1700` = Nyx 1.7.0 (Hekate 6.3.x), `1800` (6.4.0), `1820` (6.4.2), `1900` (6.5.0), `1910` (6.5.1), `1940` (6.5.4), `1950` (6.5.5). Hekate compares the first three digits with the Nyx it was built for and prints "Old Nyx GUI found! There will be dragons! Update bootloader folder!" when the file is older. Hekate 6.5.5 ships with Nyx 1.9.5 (the release's title is "hekate v6.5.5 and Nyx v1.9.5"; the zip is `hekate_ctcaer_6.5.5_Nyx_1.9.5.zip`).
* **The release zip's layout:** `hekate_ctcaer_<version>.bin` in the main folder and a `bootloader/` folder holding `update.bin` (byte for byte the same payload), `sys/nyx.bin`, `sys/res.pak`, `sys/libsys_lp0.bso`, `sys/libsys_minerva.bso`, `sys/emummc.kipm`, `sys/thk.bin`, `sys/l4t/*` (bpmpfw, bpmpfw_b01, mtc_tbl_b01, sc7entry, sc7exit, sc7exit_b01) and `res/icon_payload.bmp`, `res/icon_switch.bmp`. It has no `hekate_ipl.ini`, no `nyx.ini` and no `ini/` folder. `res.pak`, the `.bso` files, `emummc.kipm` and `sc7exit_b01.bin` carry no version stamp: they are identified by hash against a release (`libsys_lp0.bso` is the same in 6.2.2 to 6.4.2, `libsys_minerva.bso` in 6.1.1 to 6.3.1, `res.pak` in 6.2.2 to 6.4.2, `sc7exit_b01.bin` only in 6.3.0 and 6.3.1, `emummc.kipm` in 6.3.1 alone among the releases checked); `thk.bin`, `bpmpfw*.bin`, `mtc_tbl_b01.bin`, `sc7entry.bin`, `sc7exit.bin` and the two icons did not change from 6.2.2 to 6.5.5.
* **Hekate saves itself** (`is_ipl_updated`): started over RCM and newer than the card's `bootloader/update.bin`, Hekate writes its running image over `bootloader/update.bin` (and, with its updater setting, over `atmosphere/reboot_payload.bin`) and touches nothing else. That image is the relocated payload plus its runtime, so it is **not byte for byte** the release's payload: SWITCH2's copy is 135 120 bytes (the release's is 110 208), starts with the same bytes up to 0x53 and differs after, yet carries the 6.5.5 stamp and the "hekate v6.5.5" text. Its modification time is the console's unset clock (2025-12-31). So a payload copy is judged by its stamp, never by its hash.
* **SWITCH2:** `bootloader/update.bin` = `atmosphere/reboot_payload.bin` (SHA-256 `9d318ee8...e785`), stamp 6.5.5; `hekate_ctcaer_6.3.1.bin` (110 368 bytes) is the 6.3.1 payload exactly; `nyx.bin` is Nyx 1.7.0; all 14 files of the 6.3.1 zip's `bootloader/` match (14 of 14; 8 of 14 against 6.5.5: `nyx.bin`, `res.pak`, both `.bso`, `emummc.kipm` and `sc7exit_b01.bin` differ); the files are dated 2025-10-13, the two copies 2025-12-31. Atmosphere's own zip also ships an `atmosphere/reboot_payload.bin` (112 160 bytes, 1.12.2): an Atmosphere update must not replace a Hekate copy the person put there.
* **Not proven:** that a console booted with the folder replaced by the 6.5.5 release stops printing the Nyx warning (from Hekate's source, not from a boot); the other Hekate-written files (`bootloader/sys/` additions by newer releases) beyond the releases listed.

## SWITCH2, read again (2026-12-02, read only: the NAND, the keys file and the game files were read through the app's own readers; nothing was written)

**The file-based emuMMC, byte facts.** `emuMMC/SD00/eMMC` holds `BOOT0` and `BOOT1` (4 194 304 bytes each) and parts `00` to `07`: `00` to `06` are 4 261 412 864 bytes (4064 MiB, Hekate's 0xFE000000 is another size: the segment is always the length of `00`), `07` is 1 438 646 272. Together 31 268 536 320 bytes = 61 071 360 sectors, the whole GPP of a 32 GB eMMC. Part `00` is the GPP itself: its first 512 bytes are zeros (the protective MBR's place; no `0x55AA`), the `EFI PART` header is at byte 512 of the part and the table at LBA 2. The app joins BOOT0, BOOT1 and the parts as one logical device, so the GPP is at `GPP_OFFSET` (8 MiB) in that device and the same GPT bytes are at offset 0 of the part file read on its own. Reading the first part through the joined device at offset 0 finds BOOT0 and so "No GPT found": the Clone screen did exactly that (fixed; `core/nandstore.rs` `real_card_layout` is the regression fixture, with sparse files of these sizes).

**What the NAND holds.** PRODINFO, PRODINFOF, the BCPKG2 partitions, SAFE, SYSTEM and USER, all opened with the card's own `switch/prod.keys` (its BIS keys). SYSTEM holds 235 registered NCAs; 234 headers decrypt, one needs `key_area_key_application_13` (key generation 0x13, firmware 20.0.0 or newer) and the key file stops at 0x12: so the SystemVersion archive cannot be read. The console's own content database (SYSTEM save `8000000000000120`, `/meta/imkvdb.arc`) lists the SystemUpdate meta (title `0100000000000816`, meta type 0x03) with version 1347420260 = 20.5.0 (`major << 26 | minor << 20 | micro << 16`): that is the emuMMC's firmware, read with the BIS keys only (`nand::read_system_update_version`, the fallback of `read_firmware`). The registry in SYSTEM lists 25 applications: 7 with content in the emuMMC's own USER storage (about 24 GB) and 18 recorded as stored on the memory card, whose folder (`emuMMC/SD00/Nintendo`) is not on the card.

**The SD seed is in the key file.** `prod.keys` written by Lockpick_RCM carries `sd_seed` (16 bytes). On SWITCH2 it is byte for byte the seed the emuMMC's NAND holds (bytes 0x10..0x20 of the `/private` file of save `8000000000000043`), and the first 16 bytes of that file equal the card's `Nintendo/Contents/private`: the emuMMC is a copy of the console's own storage. With that seed every one of the 394 files below the card's root `Nintendo/Contents/registered` unwraps (the NAX0 header MAC verifies for each), so SysNAND content can be read from the card with no NAND at all. A wrong seed opens none, which is how a key file of another console is told apart (`core/sysnand.rs::open` proves the seed on the first files).

**Reading a game list without a registry.** Each content file is a NAX0-wrapped NCA. Its Meta NCA (content type 1) holds a PFS0 with a `.cnmt`; the CNMT (`ncmdb::parse_cnmt`) has the title id, version, kind (0x80 application, 0x81 patch, 0x82 add-on; the extended header's first 8 bytes are the application id for a patch and an add-on) and the list of contents (id, size, type; delta fragments are optional). From that the app builds the same inventory the console's registry would give (`Scan::inventory`), with every record on the memory card and sizes taken from the real files. A Meta NCA of a newer key generation than the key file holds cannot be opened: its title is then known only through its update and extras, and the card has "files nothing names" (4.3 GB on SWITCH2) that belong to it. Real result: 18 games, 18 updates, 121 extras, 394 files, 177 623 769 088 bytes, every game named from its Control content.

**The version list.** The console's `/version_list_db` (save `…0180`) is the update reminder the console fills when it learns of an update (the eShop, an install by the console's own installer). SWITCH2's emuMMC lists three games with a patch installed and running (v589824, v65536, v786432) and `0` in the version list: games updated by another tool leave it at 0. Nothing the console uses to start a game depends on it, so `records_disagree` no longer reports it.

**The card's keys cannot name everything.** SWITCH2's key file has master keys to 0x12 and the `sd_seed`; a Meta NCA of key generation 0x13 (firmware 20.0.0 or newer; one game's main part) is "needs a newer key" in `Scan::need_newer_keys`. Dumping the keys again with the console's latest firmware adds the missing generations.

## Names and pictures from the card first, the Game names database second (2026-12-02, `core/titleinfo.rs`, `core/namesdb.rs`, `core/titlenames.rs`; read only against SWITCH2)

**What was proven on SWITCH2.** All 18 games on the card (and the 7 titles in its emuMMC's own storage) are named with their maker, display version and a 256x256 picture from the Control content alone, with the card's own `switch/prod.keys` and its `sd_seed`: no network, no database. A game whose base is not on the card (an update and extras only) gets its name and picture from its newest update's Control (Pokémon Violet's base is in the emuMMC's storage; Pokémon Legends: Z-A's Meta file needs `key_area_key_application_13`, key generation 0x13, which the card's key file lacks, but its update's Control opens). The NCA header opens with the header key alone, so the title a key-gapped Meta file belongs to is still known (`nand::nca_header_info`: `program_id` at 0x210, the key generation at 0x206 and 0x220); `core/sysnand.rs` uses that to say WHICH game needs which key (`Scan::key_gaps`). A title id's low 12 bits say what it is: `000` a game, `800` its update, anything else an extra whose game is the id's block minus 0x1000.

**What a Control said is kept per console** (`IconCache::with_names`): `<cache>/controls/<console code>/<application id>-v<version>-<first 16 hex of the Control content id>.nacp`, the raw 0x4000 bytes of `control.nacp`, mode 0600 in a 0700 folder; the picture stays in `<cache>/icons/` under its existing name. The key is game + version + Control content id (a new Control content, for example new artwork, is a new key) inside a folder per console, so one console's cache is never read for another. A kept name whose picture is gone is read again. The second look at SWITCH2's games took 0.7 s instead of 9.9 s (a debug build, SWITCH2's 394 files, the 18 Controls cached).

**The console code** is the first 64 bits of a SHA-256 over device-unique key material (`device_key`, else the BIS keys), four groups of four hex digits (`B855-E5CA-D04A-26CD`); it starts with the old 32-bit code. SWITCH2 and SWITCHTEST have different codes: their keys are different consoles'.

**The public list** (`https://raw.githubusercontent.com/blawar/titledb/master/US.en.json`, MIT; measured 2026-12-02): an object keyed by the eShop `nsuId`, each entry `{ id, name, publisher, iconUrl, bannerUrl, description, releaseDate, size, ... }`; 37 473 entries, 29 774 with a 16-digit `id`, 19 601 with an `iconUrl`. 90 699 593 bytes of text, 26 131 589 bytes on the wire with `Accept-Encoding: gzip` (the host compresses; `ETag: W/"..."` is sent and a conditional request is answered 304 in about 0.8 s). One title id can have several entries (the game, bundles with an expansion pass, a Nintendo Switch 2 edition): the app keeps the plain one (one with a publisher, not a bundle or an edition, the shortest name) and borrows a missing picture or publisher from the others. Names keep their trademark signs (`Pokémon™ Violet`). `iconUrl` is `https://img-eshop.cdn.nintendo.net/i/<64 hex>.jpg`; the app keeps only the hash and builds that address itself, so no other host can ever be reached through the list. The cache (`title-names.json`, version 2) holds `names`, `publishers` and `pictures` (id -> hash) plus `fetched_at` (last confirmed), `updated_at` (when it changed), `etag` and `last_modified`: about 4 MB for the 29 572 names read on 2026-12-02 (the first download, in a debug build: 15 s and 195 MB at most in memory; later looks 0.8 s). Neighbouring files in the repository (`GB.en.json`, `US.es.json`, the other regions) are the same schema in other regions and languages and about as large; `versions.json` is 1.7 MB but holds update numbers, not names; there is no smaller names-only file, so `US.en.json` is the one.

## emuMMC backups: the image, its record and its checksum (2026-12-02, `core/emmcbackup.rs`; proven on generated images, not on a card yet)

**One image, one format for both kinds of emuMMC.** A backup is ONE raw file in the repository folder (`~/switch-sd-backups`), `emummc-<card label>-<yyyymmdd-hhmmss>.img`, in the layout `core/emmcrestore.rs` already reads: 16 MiB the console never reads, then BOOT0 (4 MiB), BOOT1 (4 MiB) and the GPP at 24 MiB. For an emuMMC on its own partition (type 0xE0) the image is the partition itself, byte for byte (SWITCHTEST: 31 305 236 480 bytes). For an emuMMC kept as files (Hekate's `emuMMC/<name>/eMMC`) the image is 16 MiB of zeros followed by the joined files in order (BOOT0, BOOT1, `00`, `01`, ...), so it is 16 MiB longer than the files and the restore reads it 16 MiB in (`ShiftedReader`); this was chosen over a folder of part files because it is one file, one hash, one size check, and the existing compare, delta, writer and read-back run unchanged. Byte exact: the copy is hashed while it is written (one pass over the source) and read back from the repository's disk afterwards.

**Next to it:** `<image>.sha256` (`<hash>  <file name>`, read by `sha256sum -c` and by the restore's own check) and `<image>.manifest.json` (the record). While a copy is being made it is `<image>.part`; the rename makes it a backup, and a stop or a failure deletes it. A backup that does not read back the same is deleted.

**The record** (format 1; written under a temporary name and renamed, so it is whole or absent; never a key):

| Field | Meaning |
| --- | --- |
| `format` | 1. A record of a newer format is shown as "record can't be read" and counts as no record |
| `id` | the file's stem |
| `created`, `app_version` | RFC 3339 UTC, the app that made it |
| `reason` | `manual`, `before firmware update` or `before restore` |
| `source.label` | the label of the card's data partition |
| `source.mbr_signature` | the 4-byte disk signature in the card's partition table (bytes 0x1b8 to 0x1bc, lowercase hex in disk order: SWITCHTEST reads `ee37f785`, which `lsblk` shows byte-swapped as `85f737ee`); for an image file copy, the 4 bytes at 0x1b8 of its first sector stand in |
| `source.fat_serial` | the volume serial of the data partition (`8A7B-667C`; FAT32 at 0x43, FAT16 at 0x27, exFAT at 0x64 of its first sector; verified against `lsblk` on SWITCHTEST) |
| `source.size_bytes` | the whole card |
| `source.partition_start`, `partition_bytes` | the emuMMC partition (partition-based only) |
| `console.fingerprint` | the console code (64 bits of a SHA-256 over device-unique key material, `B855-E5CA-D04A-26CD`); null when the keys hold none or only zeros |
| `console.keys_source` | `card_file`, `workspace`, `environment` or `home_folder` |
| `emummc.kind`, `emummc.bytes` | `partition` or `files`; the emuMMC's own size (the image of files is 16 MiB longer) |
| `firmware_version` | the firmware, when the keys could read it |
| `image.file`, `image.bytes`, `image.sha256` | the image |
| `verified_at` | when a read-back last matched `image.sha256` (null: not checked yet) |
| `check_failed_at` | when a check last found the image is not what was recorded (cleared by a match) |

A backup made without a record gets one with `emummc_backup_record`: it keeps the checksum and the firmware and leaves `source`, `console` and `emummc` empty, so every restore guard treats it as `unknown`.

**What a record is used for.** A restore compares it with the target card (`docs/DESIGN_SD_CARE.md` section 38): `match`, `different_card`, `different_console`, `unknown`, and the refusals `missing`, `size_differs`, `type_differs`. The card's identity is read from its first sectors (read-only); the console code from the keys the card is read with.

## Homebrew layout of the owner's apps, and the EdiZon-SE package (read 2026-12-03, read-only)

* **Old flat layout and the newest package folders** (from the care package cache, the apps' own zips): Checkpoint 3.10.1 kept `switch/Checkpoint.nro`, Checkpoint 5.3.0 puts `switch/Checkpoint/Checkpoint.nro`; Moonlight-Switch `switch/Moonlight-Switch.nro` to `switch/Moonlight-Switch/Moonlight-Switch.nro`; themezer-nx `switch/themezer-nx.nro` to `switch/ThemezerNX/themezer-nx.nro`; NXThemes Installer `switch/NXThemesInstaller.nro` to `switch/Switch_themes_Installer/NXThemesInstaller.nro`. The names inside the old and the new NROs agree (NACP title: `Checkpoint`, `Moonlight`, `Themezer-NX`, `NXThemes Installer`; the authors share a name), which is the identity proof of a layout move (docs/DESIGN_SD_CARE.md 41).
* **Homebrew App Store `Edizon` (3.8.37, 2023)** lists `/switch/breeze/reeze/hbmenu.nro` as its `binary`; that file is the Homebrew Menu (NACP title `nx-hbmenu`, author `switchbrew`, version `3.4.0`), bundled with Breeze. The store zip holds 11 files: `switch/edizon/EdiZon.nro` (title `EdiZon SE`, 15.1 MB), `switch/edizon/profile.zip`, `switch/breeze/Breeze.nro` (2.2 MB, an older build than the 5.0 MB one on the owner's card), `profile.zip`, `profilehbm.zip`, `reeze/hbmenu.nro`, `atmosphere/contents/054e4f4558454000/exefs.nsp` with `toolbox.json`, `.../010000000000000D/flags/boot2.flag` and `.../0100000000001013/exefs.nsp1`. A store `binary` therefore cannot be trusted as the identity of a file.
* **EdiZon-SE on GitHub** (`tomvita/EdiZon-SE`, API read 2026-12-03): latest stable `3.8.37a` (2025-12-10): `edizon.zip` (10 880 820 bytes, sha256 digest published) and `EdiZon_alt.zip` (without the dmnt title id check). Its zip layout was NOT inspected.
* `care-packages.json` entries gain `identities` (lower case program path to `{ title, author }`).

## Your own files on a real card (lab 2026-12-04, `card:SWITCHTEST`; the files are the owner's, so only counts are recorded)

* A folder of 53 files (48 `.nxtheme`, 2 boot pictures, 2 TegraExplorer scripts, one 0-byte `.appstore.nro.star`) was compared with the test card by content: 51 missing, 2 scripts present with other bytes (kept), none left out.
* Apply wrote 51 files (24 083 415 bytes) through the journaled writer, created 32 folders, and the app's own read-back matched; an independent file manifest of the card (SHA-256 of every file) showed exactly those 51 additions and nothing else. Undo removed the 51 files and the folders it had made: the manifest was identical to the one taken before (631 files, 171 folders).
* The card was unmounted by the desktop while the first manifest ran (the writer refused with the three-part "not open on this computer" and wrote nothing); it was mounted again with `udisksctl mount -b <partition>` and the plan was made again before applying. Not proven: a console boot with these files.


## Windows reads a card the same way (lab 2026-12-06, `card:SWITCHTEST` forwarded to a Windows Server guest)

- Disk size: `IOCTL_DISK_GET_LENGTH_INFO` needs read access and fails on the no-access handle the listing uses; `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX` works with no access, so `platform/windows.rs` takes `DiskSize` from it.
- A card shows up as `\\.\PhysicalDrive1` (bus USB, 62 534 975 488 bytes), its FAT32 volume as `F:` and the emuMMC partition as a second, letterless partition; the app identifies the card by label (`card:SWITCHTEST`) exactly as on Linux.
- Windows may leave the FAT32 volume flagged dirty after a forwarded session; the app's own checks still passed (baseline equals card before the change and after the undo), so the flag alone is not a finding.
- `lab-run` prints its numbered steps on standard error and only the report path on standard output.

## Apps shipped under other names (read 2026-12-19, `card:SWITCHTEST`, read-only)

- Ultrahand ships as the overlay `switch/.overlays/ovlmenu.ovl` (NACP version `2.5.4`); the store entry names `switch/Ultrahand-Reload/Ultrahand-Reload.nro` (its own version `1.0.1`) as the binary, so the overlay is found by `KNOWN_FILES` and the companion app is claimed by `COMPANIONS`, not listed as an app of the owner's own.
- ldn_mitm's version line (`1.22.2`) is read from the overlay `switch/.overlays/ldnmitm_config.ovl`; the configuration app `switch/ldnmitm_config/ldnmitm_config.nro` has a number of its own (`v2.2.1`), so it is a companion of the module and never compared with the store's `1.22.x`.
- The store writes dates with slashes (`12/02/2025`, `updated` as `17/03/2023`) where JKSV's own file says `12.02.2025`; the two are the same date, so `compare_versions` reads a slash-only number as dots. The store's `updated` stays text.
- A store entry can trail its project by years (Sysmodules Manager lists `1.3.1` from 2023 while the card holds `1.5.3`): when the file is newer than the list, the app's own GitHub releases are asked once as a second opinion before it says "newer than the list".

## Versions proven by content, Breeze's package and Ultrahand's own overlay loader (read 2026-12-19, `card:SWITCHTEST`, read-only; files hashed with SHA-256 against the remembered package lists in `care-packages.json`)

- A version proven by files: every one of the 96 files of the remembered `mission_control@0.16.1` is on the card byte for byte (the app is a background module with no readable label, and the newest, `0.16.2`, is not remembered), and all 43 files of `breeze_beta@beta108.4c` are too. `carecontent::refine_apps` takes such a version as the installed one (`read_from: files`) only when every file of one remembered version matches (the highest of several identical ones) and only when the card's own record or libget does not state a version; a partial match proves nothing.
- Breeze's package (`breeze_beta`) is not one program: it fills `switch/breeze/` (`Breeze.nro`, `hbmenu.nro`, templates, zips, `.focus` and `.txt` files and `reeze/` with `Breeze.nro` (an older copy), `Breezehelper.nro`, `ftpexe.nro` (ftpsrv), `hbmenu.nro` and `switch_il2cpp_metadata.nro`), `switch/reboot_to_hekate.nro`, three `atmosphere/contents/*/exefs.nsp` modules (its sys-ftpd variants) and `config/sys-ftpd-10k/config.ini`. None of those `.nro` files is an app of its own, so they are claimed by Breeze (by every remembered version of its package, else by the fixed folder `switch/breeze/` and `switch/reboot_to_hekate.nro` once Breeze itself is on the card).
- A word before the numbers (`beta108.4c`, `beta129.09`) is ordered by the numbers after it when both sides use the same word; `beta108.4c` is older than `beta129.09`, and different words or a word on one side only are never ordered.
- Ultrahand ships its own overlay loader: `ultrahand_overlay@2.5.4` and `@2.6.5` both contain `atmosphere/contents/420000000007E51A/{exefs.nsp,flags/boot2.flag,toolbox.json}`, the same title id as the stand-alone nx-ovlloader. The loader on the card is byte-identical to the one in `2.5.4`, not to the store's `nx_ovlloader@1.0.7` (another project's build); `2.6.5` ships a different `exefs.nsp` and `toolbox.json`. A module whose own files that differ from its package are all files another installed app ships is shown as coming with that app (`reason.code: comes_with`).
- A background module may state its version in `atmosphere/contents/<title id>/toolbox.json` (`"version"`), and most do not: on this card only SaltyNX (`2.1.4`) and the Overlay Loader (`2.0.3`) do; Mission Control, sys-ftpd, sys-patch, ldn_mitm and pad-macro have a name and nothing else. The app reads it as `read_from: toolbox` and says plainly when there is none.
- Observed, not explained: the card's `ovlmenu.ovl` is the `2.6.5` file (and the card's record says `2.6.5`), while most other files of the `2.6.5` package (loader, themes, language files) are still the `2.5.4` ones, so Ultrahand's package is only partly applied.
- A version proven by content counts for boot files too (2026-12-19): an app whose version was read from the card's own content, that is its own `toolbox.json` or files that are byte for byte one remembered package (`read_from` `toolbox`, `files`), and is older than the newest has its `atmosphere/contents/<title id>/exefs.nsp` replaced like any other program file; a version read from an install record or the store's records (they say what was installed, not what the bytes are now: the lab `care-refuse-changed` changes one byte of an installed file and expects it kept), from a file's own label or from a title id does not, and neither does a date (a file's modified time is shown as a clue only, since tools that copy files give them new dates). A differing file whose bytes are exactly the same path in an older remembered version of the same app also counts. The person can still choose "Use the newest build" for any app (`replace`).

## Boot payloads kept as apps (read 2026-12-20, `card:SWITCHTEST`, read-only; sizes only, files hashed against `care-packages.json`)

- Six apps of the starter list are on the card as payloads in `bootloader/payloads/`, not as `.nro` files: `CommonProblemResolver.bin` (86 085 bytes), `FuseCheck.bin` (87 779), `Lockpick_RCM_Pro.bin` (112 451), `LockSmith-RCM.bin` (125 782), `prodinfo_gen.bin` (83 776) and `TegraExplorer-Ext.bin` (123 304). Four more payloads sit beside them that are no app of the list: `fusee.bin`, `hekate_ctcaer_6.5.5.bin`, `reboot_payload.bin` and `ultrahand_updater.bin`. The Homebrew screen said "not on card" for all six because the app scan only looked at `.nro` and `.ovl` files, background modules and records.
- A payload has no name, author or version inside it (no NACP), so only its file name says what it is. The names that match are the ones the starter list already gives: the id, the display name, and the repository names including the alternative build (`TegraExplorer-Ext` is `sthetix/TegraExplorer-Ext`, `Lockpick_RCM_Pro` is `sthetix/Lockpick_RCM_Pro`). The store (`repo.json`) lists TegraExplorer 4.2.0 with `binary: "none"` and none of the other five; none of the 519 packages has a `.bin` as its main file.
- `TegraExplorer-Ext.bin` (123 304 bytes) is not the 124 954-byte `TegraExplorer.bin` of the remembered `tegra_explorer@4.2.0` package: a different build, so its version cannot be told from the files.
- The remembered package lists named an app's loose `.bin` at the card's top level (`tegra_explorer@4.2.0` lists `TegraExplorer.bin`), because the release's archive carries it loose at its top. The app now stages an app's loose top-level `.bin` in `bootloader/payloads/` (where the card's own payloads are, and where a loose `.bin` release already went); Atmosphere's and Hekate's own archives keep their layout, and a list remembered before this is read with the same change.
- sys-ftpd on the same card is an Atmosphere module (`atmosphere/contents/420000000000000E/` with `exefs.nsp`, `flags/boot2.flag` and `toolbox.json` naming it `sys-ftpd`; no install record), while the newest package remembered for it is a `.kip` (`modules/sysftpd/sys-ftpd.kip`) with `bootloader/ini/FTP_Server.ini` and `ftpd/*.mp3`: none of its files is on the card, so the update cannot be proven to be the same app. The person may choose the newest build, which replaces the module's `exefs.nsp` and `boot2.flag` (saved first); `toolbox.json` is a settings-like file and is kept. A `.kip` is loaded by Hekate's boot list, not by Atmosphere on its own; the app says so before the choice. Not applied on a card.

## Two packagings of one module: the store's `sys-ftpd` against the project's own release (2026-12-20, read-only: the cached store list, the remembered package lists and the card's module folder)

- The starter list's FTP Server is `cathery/sys-ftpd` (alternative `JohnDeved/sys-ftpd`, title id `420000000000000E`). Its latest release (1.0.5, 2024-11-06) ships `atmosphere/contents/420000000000000E/{exefs.nsp,flags/boot2.flag,toolbox.json}` and `config/sys-ftpd/config.ini`: the same layout the card has (the card's `toolbox.json` is `{name, tid, requires_reboot: false}` with no version, and its `exefs.nsp` is neither 1.0.5 nor the older 1.0.4-light, so the version cannot be read from the files).
- The Homebrew App Store's package named `sys-ftpd` is a different thing: jakibaki's project page, version "not listed", category legacy, and a package of `modules/sysftpd/sys-ftpd.kip`, `bootloader/ini/FTP_Server.ini` and `ftpd/*.mp3`. A `.kip` is a Hekate kernel-initial-process that only runs when that Hekate boot entry is chosen; it is not an Atmosphere module and does not start by itself. The merge matched it with the starter by NAME (no store page names `cathery/sys-ftpd`; the store's `sys-ftpd-light` page is `cathery/sys-ftpd-light`).
- The rule that follows (`carecontent::store_package_fit`, `AppEntry::store_lists_another_project`): an entry with title ids is an Atmosphere module, so a store package may stand for it only when it ships files in `atmosphere/contents/<one of those ids>/`; otherwise the entry's own release is the newest version and the update is an ordinary one of the same files. A chosen "Use the newest build" never puts a `.kip` in an Atmosphere module's place (`other_packaging`).
- Layouts read from the remembered lists and kept store zips: the module folder is shipped by the store packages of nx-ovlloader, sys-clk, ldn_mitm, SaltyNX, padmacro and MissionControl; not by `sys-ftpd` (a `.kip`) and not by `NXthemes_Installer` (the theme installer: only an `.nro`; its title id `00FF007468656D65` is not a module, so the plan uses its own release, which has the same files).

## Signature patches: which folders are "static" (2026-12-23, `core/cardfacts.rs`; sources read 2026-12-23, the card read-only)

Signature patches (sigpatches) are the old way to let the console run unsigned content: patch files for `es`, `nifm` and `fs` placed on the card. sys-patch (title id `420000000000000B`) makes the same patches
in memory at boot, so when it is installed the static files are redundant, and next to it they can fight it (a static file for an older firmware). **Only a documented list of names counts as a static signature patch;
a patch folder's presence alone does not.** The card of the owner's test card (SWITCHTEST) has `atmosphere/exefs_patches/bluetooth_patches`, `btm_patches`, `hid_patches`, `audio_mastervolume` and `SaltyNX_Fixes`: other
people's patches (Bluetooth, HID, volume, SaltyNX), none of them a signature patch, and an earlier version of this app wrongly called them "static signature patches" and advised deleting them.

| Where | Names (compared without regard to case) | What they patch |
| --- | --- | --- |
| `atmosphere/exefs_patches/` | `es_patches` | `es`, the ticket service (unsigned and fake tickets) |
| `atmosphere/exefs_patches/` | `nfim_ctest`, `nifm_ctest` (a spelling variant seen) | `nifm`, the network check |
| `atmosphere/exefs_patches/` | `nim-prodinfo-blank-fix` | `nim`, blank PRODINFO |
| `atmosphere/kip_patches/` | `fs_patches` | `fs` (signature checks on content) |
| `atmosphere/kip_patches/` | `loader_patches` | the loader (unsigned program files) |
| `bootloader/` | file `patches.ini` | Hekate's own patch list for `fs` and `loader` |

A folder counts only when it holds something (an empty folder is not a patch). `Sigpatches.kind` is `static` (a listed name, no sys-patch), `sys_patch`, `both` (a listed name and sys-patch: the case that gets the
`sigpatches_both` finding and the `static_patches` tidy-up) or `none`; `Sigpatches.folders` lists the listed folder names found and `Sigpatches.paths` their paths with `bootloader/patches.ini`. Everything else in
`exefs_patches` or `kip_patches` is the person's own and is never removed (`caretidy`).

Sources (web research 2026-12-23): the GBAtemp guide "Hacking Sigpatches for Atmosphere" lists `es_patches`, `nfim_ctest`, `nim-prodinfo-blank-fix` (in `atmosphere/exefs_patches`), `fs_patches`, `loader_patches` (in `atmosphere/kip_patches`) and
`bootloader/patches.ini` as the signature patch locations and tells people who use sys-patch to delete them; the GameBrew page "IPS Patch Creator Switch" names `es_patches`, `nfim_ctest`, `fs_patches`, `loader_patches` and
`patches.ini`; the sys-patch README names the services it patches in memory (`fs`, `es`, `ldr`, `nifm`, `nim`) and has no folder list. The ITotalJustice/patches repository (the usual source of the
files) answered HTTP 451, so its README could not be read; `nifm_ctest` is a spelling variant, not found in a source. Not proven on a real card: the removal itself (`care-tidy` is proven on generated cards only).
