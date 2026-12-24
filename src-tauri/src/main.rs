// ./src-tauri/src/main.rs
//! Command-line and desktop entry point for Switch SD Manager.
//! Operational Notes: CLI commands resolve a portable workspace from `--workspace`, the
//! executable directory, or an ancestor of the current directory; `--json` emits stable data.
#![allow(clippy::pedantic)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::{Parser, Subcommand};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use switch_sd_mgr_lib as lib;

mod clihelp;
mod gamescli;
mod labcli;

#[derive(Parser)]
#[command(
    name = "switch-sd-manager",
    about = "Switch SD Manager CLI and desktop application",
    version = env!("CARGO_PKG_VERSION")
)]
struct Cli {
    /// Portable workspace root containing configs/, SD/, and RCMLoader/.
    #[arg(long, global = true, value_name = "PATH")]
    workspace: Option<PathBuf>,
    /// Use this folder or mount point as the SD card instead of the workspace SD/.
    #[arg(long, global = true, value_name = "PATH")]
    sd: Option<PathBuf>,
    /// Use this folder or mount point as the RCM loader instead of the workspace RCMLoader/.
    #[arg(long, global = true, value_name = "PATH")]
    rcm: Option<PathBuf>,
    /// Emit machine-readable JSON instead of human-oriented output.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Option<Commands>,
}

/// The long help of `mcp --allow-write`: the write tools, read from the tool list so it cannot drift.
fn mcp_write_help() -> String {
    format!(
        "Also offer the tools that change something (they build delta files, write the queue, the program file or the empty private keys folder, or write a card; the ones that build or apply a change need a `confirm` value from the matching plan): {}.",
        lib::core::mcp::write_tool_names().join(", ")
    )
}

#[derive(Subcommand)]
enum Commands {
    /// Checks every source (or one with --id) against its latest release and reports `update_available`, `up_to_date`, `not_installed`, `ahead_of_remote` or `error`. Needs the network; nothing is installed.
    Check {
        /// Only this source id (default: every source).
        #[arg(short, long)]
        id: Option<String>,
    },
    /// Installs the updates of the given sources (`--all` for every source with a newer release) with the same safe staging, backup and rollback as the app.
    Update {
        /// Source ids (see `check`).
        ids: Vec<String>,
        /// Update every source that has a newer release.
        #[arg(short, long)]
        all: bool,
    },
    /// Validate the portable workspace without performing network or install work.
    Doctor,
    /// Read the installed firmware version from a NAND image or an emuMMC, read-only.
    /// Needs the console's prod.keys. Use --image for a Hekate rawnand dump (first part),
    /// or --sd for a card whose emuMMC is file-based or (with --disk) partition-based.
    NandInfo {
        /// First part of a raw NAND (GPP) image, for example rawnand.bin.00.
        #[arg(long)]
        image: Option<PathBuf>,
        /// Card root containing emuMMC/emummc.ini (and switch/prod.keys by default).
        #[arg(long)]
        sd: Option<PathBuf>,
        /// Whole-card block device (for example /dev/sdc) for a partition-based emuMMC.
        #[arg(long)]
        disk: Option<PathBuf>,
        /// prod.keys path; defaults to <sd>/switch/prod.keys.
        #[arg(long)]
        keys: Option<PathBuf>,
        /// Byte offset of the GPP image inside --image (0 for a Hekate rawnand dump; for an
        /// image of a partition-based emuMMC partition it is (sector - partition start + 0x4000) * 512).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
    },
    /// Read-only: generates the content database records a firmware package implies and, with
    /// --compare-save, compares them with a real database save extracted by nand-extract.
    FirmwareDb {
        /// Unpacked firmware folder (the `*.nca` files, for example SD/firmware).
        #[arg(long)]
        dir: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Extracted `/save/8000000000000120` file to compare against.
        #[arg(long)]
        compare_save: Option<PathBuf>,
    },
    /// Read-only: lists or extracts the RomFS files of an NCA (for example a boot image package).
    NcaRomfs {
        /// The NCA file.
        #[arg(long)]
        nca: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Write the files here (owner-only); without it only names and sizes are listed.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Read-only: writes one decrypted raw partition (for example BCPKG2-1-Normal-Main) to a file.
    NandPartition {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// The partition's name.
        #[arg(long)]
        name: String,
        /// BIS key to decrypt with, for example bis_key_00.
        #[arg(long)]
        bis_key: String,
        /// File to write the decrypted partition to.
        #[arg(long)]
        out: PathBuf,
    },
    /// Read-only: checks the four BCPKG2 boot partitions of an image against the boot image
    /// packages of a firmware folder.
    FirmwareBoot {
        /// The folder to read.
        #[arg(long)]
        dir: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// mariko or erista (selects which boot image packages apply).
        #[arg(long)]
        hardware: String,
    },
    /// Read-only: verifies a save container (header hash, header signature, every IVFC level).
    SaveVerify {
        /// The save container file.
        #[arg(long)]
        save: PathBuf,
        /// prod.keys; when given the header signature is checked with its save_mac_key.
        #[arg(long)]
        keys: Option<PathBuf>,
    },
    /// Read-only: copies one file out of a save container (any length) to a new file.
    SaveRead {
        /// The save container file.
        #[arg(long)]
        save: PathBuf,
        /// The file's path inside the save.
        #[arg(long)]
        path: String,
        /// The new file to write.
        #[arg(long)]
        out: PathBuf,
    },
    /// Read-only: lists the files inside a save container (path and length).
    SaveLs {
        /// The save container file.
        #[arg(long)]
        save: PathBuf,
    },
    /// Read-only: compares two saves file by file and reports added, removed and changed files,
    /// with the changed byte ranges of files whose length is unchanged.
    SaveDiff {
        /// The save container from before.
        #[arg(long)]
        before: PathBuf,
        /// The save container from after.
        #[arg(long)]
        after: PathBuf,
    },
    /// Writes a NEW save file in which one file's content is replaced (the input is never
    /// modified). Meant for rehearsal on extracted saves.
    SaveReplace {
        /// The save container file.
        #[arg(long)]
        save: PathBuf,
        /// Path inside the save, for example /meta/imkvdb.arc.
        #[arg(long)]
        path: String,
        /// File whose bytes become the new content (at most one 16 KiB block).
        #[arg(long)]
        data: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// The new save container to write.
        #[arg(long)]
        out: PathBuf,
        /// Unix time stored in the save; defaults to now.
        #[arg(long)]
        timestamp: Option<u32>,
    },
    /// Writes a NEW save file after a batch of edits applied as one commit (the input is never
    /// modified, an existing --out is refused). Order: --delete, --rmdir, --mkdir, --set, --patch.
    /// The result is re-parsed, structure-checked and fully verified before it is written.
    SaveEdit {
        /// The save container file.
        #[arg(long)]
        save: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// The new save container to write.
        #[arg(long)]
        out: PathBuf,
        /// Delete a file, for example /kvs/00a00708105d0001.val (repeatable).
        #[arg(long)]
        delete: Vec<String>,
        /// Delete this empty directory inside the save.
        #[arg(long)]
        rmdir: Vec<String>,
        /// Create this directory inside the save.
        #[arg(long)]
        mkdir: Vec<String>,
        /// PATH=FILE: create or replace a file with the bytes of FILE, any length (repeatable).
        #[arg(long)]
        set: Vec<String>,
        /// PATH@OFFSET=HEXBYTES: overwrite bytes inside an existing file (repeatable).
        #[arg(long)]
        patch: Vec<String>,
        /// Unix time stored in the save; defaults to now.
        #[arg(long)]
        timestamp: Option<u32>,
    },
    /// Read-only: lists a SYSTEM directory with each entry's FAT attribute byte.
    NandLs {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Directory inside the partition, for example Contents/registered.
        #[arg(long)]
        path: String,
        /// BIS-encrypted FAT partition to read: SYSTEM (default) or USER.
        #[arg(long, default_value = "SYSTEM")]
        partition: String,
        /// Stop after this many entries.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Rewrites the content folders of the console storage the way the console writes them (no
    /// long-name entries, archive-bit part files). Needed for games installed by earlier versions of
    /// the installer, which the console cannot move or delete cleanly. Builds a DELTA only (the card
    /// is never written here); apply it with `delta-apply`. `--image` may be `card:LABEL`.
    RepairContentFolders {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Write the change as a delta file instead of changing the image (a card is never written by this).
        #[arg(long)]
        delta_out: PathBuf,
    },
    /// Read-only diagnostic: lists a directory of a BIS-encrypted FAT partition (SYSTEM or USER) of an
    /// emuMMC with every raw directory entry field (short name, attributes, case flags, timestamps,
    /// first cluster, size, long-name entries). Use it to compare how two tools wrote the same kind of
    /// entry. `--image` may be `card:LABEL`.
    FatDump {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Directory inside the partition, for example Contents/registered/00000002/<id>.nca
        #[arg(long)]
        path: String,
        /// The partition to read, for example USER or SYSTEM.
        #[arg(long, default_value = "USER")]
        partition: String,
    },
    /// Offline firmware install into an emuMMC image. Without --apply this only plans (read-only,
    /// works on any image or device). With --apply --yes it writes, but only to a regular file:
    /// use it on a copy of an image, never on a card or the original backup.
    FirmwareInstall {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// Unpacked firmware folder (the `*.nca` files).
        #[arg(long)]
        dir: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// mariko or erista (selects the boot image packages).
        #[arg(long)]
        hardware: String,
        /// Write for real (an image file only; without it only the plan is shown).
        #[arg(long)]
        apply: bool,
        /// Confirms --apply.
        #[arg(long)]
        yes: bool,
        /// With --apply: write only the package1 copies in BOOT0/BOOT1 (for an image installed
        /// before that step existed).
        #[arg(long)]
        boot_only: bool,
    },
    /// Read-only: writes the decrypted sections of an NCA to a folder and prints the section table.
    NcaDecrypt {
        /// The NCA file.
        #[arg(long)]
        nca: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Where to write the result (a new file or folder).
        #[arg(long)]
        out: PathBuf,
    },
    /// Read-only: lists the NCAs of an installed content folder (for example the SD card's
    /// Nintendo/Contents/registered) with their size, program id and content type.
    NcaScan {
        /// Folder holding the hash-split subfolders, for example .../Contents/registered.
        #[arg(long)]
        dir: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
    },
    /// Read-only: writes a JSON map (path -> size, SHA-256) of every file in a BIS-encrypted FAT
    /// partition, to compare before and after something changes it (see `nand-map-diff`).
    NandFileMap {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// SYSTEM (default) or USER.
        #[arg(long, default_value = "SYSTEM")]
        partition: String,
        /// Where to write the file map (JSON).
        #[arg(long)]
        out: PathBuf,
    },
    /// Read-only: records every file (path, size, hash) of the SYSTEM and USER partitions of an
    /// emuMMC into a new folder, to compare before and after something changes it. `--image` may
    /// be `card:LABEL`.
    NandSnapshot {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// New folder to create (owner-only); refuses an existing one.
        #[arg(long)]
        out: PathBuf,
    },
    /// Read-only: lists what an NSP, XCI, NSZ or XCZ package contains (files, tickets, and with
    /// --keys the title, version, type and contents of each title) without reading file data.
    NspInspect {
        /// The package file (.nsp, .xci, .nsz or .xcz).
        #[arg(long)]
        file: PathBuf,
        /// prod.keys; without it the meta NCAs are not decoded.
        #[arg(long)]
        keys: Option<PathBuf>,
        /// Also read every NCA header (reports NCAs that need a title key).
        #[arg(long)]
        deep: bool,
        /// Also stream every NCA (decompressing NCZ) and check it against its content id. Reads
        /// the whole package; never writes.
        #[arg(long)]
        verify_content: bool,
    },
    /// Read-only: streams a package (NSP, NSZ, XCI, XCZ), decompressing NCZ entries on the fly, and
    /// checks every NCA against the content id in its name; with --keys also against the sizes
    /// and ids the meta NCAs record. Reports decoded MB/s. Never writes.
    PackageVerify {
        /// The package file (.nsp, .xci, .nsz or .xcz).
        #[arg(long)]
        file: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: Option<PathBuf>,
    },
    /// Read-only: inspects every .nsp/.xci/.nsz/.xcz below a folder (headers only) and summarises
    /// every kind of package found, to see what an installer must handle. Slow on network shares.
    PackageSurvey {
        /// Folder to walk; repeat for several folders.
        #[arg(long, required = true)]
        root: Vec<PathBuf>,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: Option<PathBuf>,
        /// New JSON file with per-file facts and the summary (owner-only; refuses an existing file).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Stop after this many packages.
        #[arg(long)]
        limit: Option<usize>,
        /// Also read every NCA header.
        #[arg(long)]
        deep: bool,
    },
    /// Scans one or more package sources (folders, mounted shares) into an index: reads headers only
    /// and decides base/update/DLC and the application from each package's content meta, never from
    /// its file name. The index is cached (path, size, modification time), so a rescan reads only
    /// what changed. Sources come from `configs/library.json` or `--root` (repeatable; the first
    /// has the highest priority). Writes only the index file (and the config with --save-config).
    LibraryScan {
        /// Library configuration (default: <workspace>/configs/library.json).
        #[arg(long)]
        config: Option<PathBuf>,
        /// Source folder; repeat for several (overrides the configuration file).
        #[arg(long)]
        root: Vec<PathBuf>,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Index file (default: <workspace>/configs/library-index.json).
        #[arg(long)]
        index: Option<PathBuf>,
        /// Read every package again instead of reusing the cache.
        #[arg(long)]
        rescan: bool,
        /// Stop after this many packages.
        #[arg(long)]
        limit: Option<usize>,
        /// Look through only the folder with this label (the other folders are not walked and keep what the index holds).
        #[arg(long)]
        folder: Option<String>,
        /// Write the --root sources to the configuration file.
        #[arg(long)]
        save_config: bool,
    },
    /// Read-only: compares the library index with an emuMMC and lists what to install, update and add
    /// as DLC, with the install-plan verdict per action and an ordered install queue. Orphans (library
    /// items without a base game), installed games with no package and outdated records are reported.
    /// `--image` may be `card:LABEL`; `--sd ROOT` includes SD-stored titles.
    LibraryPlan {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Library configuration file (default: configs/library.json in the workspace).
        #[arg(long)]
        config: Option<PathBuf>,
        /// A library folder to scan (repeatable); replaces the configured sources.
        #[arg(long)]
        root: Vec<PathBuf>,
        /// The library index JSON (default: configs/library-index.json in the workspace).
        #[arg(long)]
        index: Option<PathBuf>,
        /// Only these applications (16 hex digits, comma separated); naming one also selects its install.
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// Leave out these application ids (16 hex digits, comma separated).
        #[arg(long, value_delimiter = ',')]
        exclude: Vec<String>,
        /// Never update an application past a patch version: APP=VERSION (repeatable).
        #[arg(long)]
        pin: Vec<String>,
        /// Select DLC actions (they are always listed).
        #[arg(long)]
        include_dlc: bool,
        /// Select install actions for every library game that is not installed.
        #[arg(long)]
        include_installs: bool,
        /// Leave out updates; only add games and extra content.
        #[arg(long)]
        no_updates: bool,
        /// Where new installs go: nand, sd or auto (SD when given with --sd and it has room).
        #[arg(long, default_value = "auto")]
        storage: String,
        /// Do not read NCA headers of the chosen packages (faster, misses key and ticket gaps).
        #[arg(long)]
        no_deep: bool,
    },
    /// Read-only: plans the offline install of packages into an emuMMC. Shows, for each package,
    /// what would be added, upgraded or skipped, and the refusals (personalized tickets, damaged
    /// or compressed packages, missing keys or content, downgrades, no space...). Writes nothing.
    /// `--image` may be `card:LABEL`; `--package` and `--root` may be repeated.
    InstallPlan {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// A package file (.nsp, .xci, .nsz or .xcz); repeat for several.
        #[arg(long)]
        package: Vec<PathBuf>,
        /// Folder to walk for .nsp/.xci/.nsz/.xcz files.
        #[arg(long)]
        root: Vec<PathBuf>,
        /// nand (default) or sd.
        #[arg(long, default_value = "nand")]
        target: String,
        /// Allow installing the same title and version again.
        #[arg(long)]
        reinstall: bool,
        /// Allow installing a patch that is not newer than the installed one.
        #[arg(long)]
        allow_downgrade: bool,
        /// Stop after this many packages.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Read-only: plans the removal of a game, update or DLC from an emuMMC: the records, tickets and
    /// content files that go, and the content that stays because another title uses it. Writes
    /// nothing. `--image` may be `card:LABEL`.
    UninstallPlan {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Title id (16 hex digits) of the application, update or add-on to remove.
        #[arg(long)]
        title: String,
        /// Keep the title's tickets in ES (default true: the console keeps tickets when content is
        /// deleted); pass `--keep-tickets false` to remove them too.
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        keep_tickets: bool,
        /// Remove only this title, not an application's update and add-ons.
        #[arg(long)]
        no_cascade: bool,
    },
    /// Installs packages (NSP, NSZ, XCI, XCZ) into the NAND USER storage of an emuMMC IMAGE FILE, or
    /// (`--target sd`) onto the memory card side. Without --apply it only plans. With --apply --yes it
    /// writes: NCAs, tickets, version lists, application records and the content database. It never
    /// writes a card or device itself: for a card (`--image card:LABEL`) add --delta-out and the changes
    /// go to a delta file that `delta-apply` writes. Refuses symbolic links, read-only files and backup
    /// images; runs a consistency check before and after.
    Install {
        /// An emuMMC image file, or `card:LABEL` to build a delta for an attached card (the card itself is only read).
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (25165824 for an image of an emuMMC partition).
        #[arg(long, default_value_t = 25165824)]
        base_offset: u64,
        /// A package to install (.nsp, .xci, .nsz or .xcz); repeat for several.
        #[arg(long)]
        package: Vec<PathBuf>,
        /// Allow installing the same title and version again.
        #[arg(long)]
        reinstall: bool,
        /// Allow installing a patch that is not newer than the installed one.
        #[arg(long)]
        allow_downgrade: bool,
        /// Keep each package's required system version in the database (by default it is zeroed,
        /// as on a real emuMMC).
        #[arg(long)]
        keep_required_system_version: bool,
        /// Write for real (otherwise only the plan is shown).
        #[arg(long)]
        apply: bool,
        /// Confirms --apply.
        #[arg(long)]
        yes: bool,
        /// Run the install on a copy-on-write overlay and write the result as a DELTA file instead of
        /// changing the image. The base (an image or a card, `--image` may be `card:LABEL`) is only ever
        /// opened read-only; apply the delta to a card with `delta-apply` (the platform's own administrator prompt).
        #[arg(long)]
        delta_out: Option<PathBuf>,
        /// Fixed unix time for registration fields (reproducible installs, for tests).
        #[arg(long)]
        timestamp: Option<u32>,
        /// With --delta-out: also write a sparse image holding only the base pages this run read (a
        /// minimal rehearsal copy of the card for tests).
        #[arg(long)]
        minimal_image: Option<PathBuf>,
        /// Where the content is installed: nand (the emuMMC's USER partition, default) or sd (the SD
        /// card's Nintendo folder, encrypted with the console's SD seed; needs --sd-root).
        #[arg(long, default_value = "nand")]
        target: String,
        /// With --target sd: the mounted SD card root (or a scratch copy of its folder layout). The
        /// main card (label SWITCH SD) is refused.
        #[arg(long)]
        sd_root: Option<PathBuf>,
    },
    /// Removes a game, update or DLC from an emuMMC IMAGE FILE, or builds the delta that does it on a
    /// card (`--delta-out`). Without --apply it only plans. Steps confirmed by console labs (a DLC, an
    /// update, a base-only game on console storage or on the memory card, and the cascade as that
    /// sequence) apply directly; the rest (add-ons or updates stored on the memory card, ticket removal)
    /// are flagged unverified and need --unverified-ok. Removing a game stored on the memory card with
    /// --delta-out is not offered here: use the app, the MCP server or `queue-add --uninstall`. Same
    /// safety rules as `install`.
    Uninstall {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 25165824)]
        base_offset: u64,
        /// Title id (16 hex digits) of the application, update or add-on.
        #[arg(long)]
        title: String,
        /// Keep the title's tickets in ES (default true, as the console does); `--keep-tickets false`
        /// removes them too.
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        keep_tickets: bool,
        /// Remove only the title given, not its update and add-ons.
        #[arg(long)]
        no_cascade: bool,
        /// Write for real (an image file; without it only the plan is shown).
        #[arg(long)]
        apply: bool,
        /// Confirms --apply.
        #[arg(long)]
        yes: bool,
        /// Run steps that no real console has confirmed yet.
        #[arg(long)]
        unverified_ok: bool,
        /// Write the result as a DELTA file instead of changing the image (see `install`).
        #[arg(long)]
        delta_out: Option<PathBuf>,
        /// Fixed unix time for registration fields (reproducible runs, for tests).
        #[arg(long)]
        timestamp: Option<u32>,
        /// With --delta-out: also write a sparse image of the base pages this run read.
        #[arg(long)]
        minimal_image: Option<PathBuf>,
        /// With SD-stored titles: the mounted SD card root (or a scratch copy of its folder layout).
        #[arg(long)]
        sd_root: Option<PathBuf>,
    },
    /// Read-only: summarises a delta file built by `install --delta-out`: target card, ranges and bytes
    /// per partition, and what applying it would change.
    DeltaInfo {
        /// The delta file.
        file: PathBuf,
    },
    /// Read-only: checks a delta file against a card or image: whether every range still holds the
    /// bytes the delta was computed from (ready to apply), or the new bytes (already applied).
    /// `--image` may be `card:LABEL`.
    DeltaVerify {
        /// The delta file.
        file: PathBuf,
        /// The card or image to check the delta against (`card:LABEL`).
        #[arg(long)]
        image: PathBuf,
    },
    /// Read-only light snapshot of a test card for hardware labs (about two minutes, no game data is
    /// hashed): every SYSTEM save of the emuMMC, the names in the USER partition's registered content,
    /// the card's Nintendo folder (use `--sd ROOT`, or it is found from the card label) and the
    /// installed-titles inventory. `--image` is `card:LABEL` or an image; the main card is refused;
    /// the output folder must not exist.
    LabCapture {
        /// The test card to capture: `card:LABEL` (the main card is refused).
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// New folder to create (owner-only).
        #[arg(long)]
        out: PathBuf,
        /// The label `--image` was addressed by (filled in from `card:LABEL`).
        #[arg(skip)]
        card_label: Option<String>,
    },
    /// Read-only decoded comparison of two `lab-capture` folders: which saves changed and what changed
    /// in the ns records and index, version lists, ES tickets, content database, USER content and SD
    /// tree. The text output is the format the earlier lab notes use; `--json` gives the same data.
    LabDiff {
        /// The capture folder from before.
        #[arg(long)]
        before: PathBuf,
        /// The capture folder from after.
        #[arg(long)]
        after: PathBuf,
    },
    /// Read-only: lists every file of a test card (`--card card:LABEL`) or of a folder (`--dir`) with its size and
    /// SHA-256, and every folder, sorted, into a new JSON file: the product's replacement for `find | sha256sum`.
    /// `Nintendo/` (console data) and operating-system junk are left out unless `--include-nintendo`; a key file
    /// (`*.keys`) is listed by size and never read. The same card state always gives the same file. The main card is refused.
    LabFilesCapture {
        /// The test card: `card:LABEL`.
        #[arg(long)]
        card: Option<String>,
        /// A folder instead of a card (a generated lab card, or a copy of one).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// The manifest file to write (it must not exist).
        #[arg(long)]
        out: PathBuf,
        /// Also list `Nintendo/`.
        #[arg(long)]
        include_nintendo: bool,
    },
    /// Read-only: compares two `lab-files-capture` manifests and says which files were added, removed or changed (with
    /// both hashes) and which folders appeared or vanished. Exit code 0 when they are equal, 1 when they differ.
    LabFilesDiff {
        /// The manifest from before.
        before: PathBuf,
        /// The manifest from after.
        after: PathBuf,
    },
    /// Writes a generated lab card, a Switch-card-shaped folder (Atmosphere, Hekate, a Home Menu theme, the person's own
    /// settings, console data) with a marker file, for the scenarios and fixtures that use the fake sources. It refuses a
    /// folder that is not empty and the main card's folder.
    LabFakeCard {
        /// The new folder.
        #[arg(long)]
        out: PathBuf,
        /// Atmosphere and Hekate one release behind (default: current).
        #[arg(long)]
        behind: bool,
    },
    /// Lab fixture: installs an app on a test card as an OLDER build (a few bytes of its main file changed, and a record
    /// that says an older version), through the journaled writer, so the next plan says update. Written to the lab
    /// journal so `lab-fixture-clean` puts it back. On a real card it needs `--yes`; the main card is refused.
    LabFixtureOlder {
        /// The test card: `card:LABEL`.
        #[arg(long)]
        card: Option<String>,
        /// A generated lab card (fake sources).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// The app (its id as My SD shows it; `labpad` on a generated card).
        #[arg(long)]
        item: Option<String>,
        /// Confirm the write on a real card.
        #[arg(long)]
        yes: bool,
    },
    /// Lab fixture: appends one byte to a file the card's record names for the app, so it no longer matches the record and
    /// the engine must keep it. Journaled like `lab-fixture-older`; needs `--yes` on a real card.
    LabFixtureModified {
        /// The test card: `card:LABEL`.
        #[arg(long)]
        card: Option<String>,
        /// A generated lab card (fake sources).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// The app.
        #[arg(long)]
        item: Option<String>,
        /// Confirm the write on a real card.
        #[arg(long)]
        yes: bool,
    },
    /// Lab fixture: puts back, newest first, exactly the runs the lab made (the lab journal on this computer lists them),
    /// checks that the card's file manifest equals the baseline taken before the first fixture, and removes the journal.
    /// Exit code 1 when the card differs from the baseline. Needs `--yes` on a real card.
    LabFixtureClean {
        /// The test card: `card:LABEL`.
        #[arg(long)]
        card: Option<String>,
        /// A generated lab card (fake sources).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Confirm the write on a real card.
        #[arg(long)]
        yes: bool,
    },
    /// Runs a whole hardware lab as a scenario with every step asserted (PASS or FAIL in plain words on standard error, a
    /// JSON report saved): `care-install`, `care-replace`, `care-refuse-changed`, `care-nothing-to-do`, `care-themes`,
    /// `care-set-up`, `care-tidy`, `boot-menu`, `care-firmware`, `care-firmware-force`, `care-interrupt`, `emummc-files`, or `all`. With `--dir FOLDER` it runs on a generated lab card with the fake sources (no network,
    /// no hardware: what CI runs). With `--target card:LABEL --real --yes --item ID` it runs the same steps on a real test
    /// card with the real sources; the main card is refused and the card is put back at the end of every scenario.
    LabRun {
        /// The scenario, or `all`.
        scenario: String,
        /// A real test card: `card:LABEL` (needs `--real`).
        #[arg(long)]
        target: Option<String>,
        /// A folder for a generated lab card (fake sources).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// The app to install and update on a real card (the fake app on a generated card).
        #[arg(long)]
        item: Option<String>,
        /// Use the in-process fake release source (the default with `--dir`).
        #[arg(long)]
        fake_sources: bool,
        /// Run on a real card with the real online sources.
        #[arg(long)]
        real: bool,
        /// Where to save the JSON report (a new file; default: the lab reports folder in the app's data folder).
        #[arg(long)]
        report: Option<PathBuf>,
        /// Confirm that a real card may be written.
        #[arg(long)]
        yes: bool,
        /// Show the engine's progress lines on a real run.
        #[arg(long)]
        verbose: bool,
    },
    /// Read-only: lists the games installed in an emuMMC (applications, updates, DLC, their content,
    /// tickets and registration), decoded from the console's own system saves and cross-checked.
    /// `--image` may be `card:LABEL`.
    InstalledTitles {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Also read each application's name, publisher, display version, icon and size breakdown
        /// from its Control content (the JSON gains a `titles` list next to `inventory`).
        #[arg(long)]
        metadata: bool,
    },
    /// Read-only: names, publishers, display versions, icons and size breakdowns of the games in an
    /// emuMMC (`--image`, which may be `card:LABEL`; SD-stored titles need the mounted card with the
    /// global `--sd ROOT`) or of package files (`--package`, NSP/NSZ/XCI/XCZ, repeatable). The newest
    /// installed update's Control content supplies the metadata. Icons go to `--icons-out DIR`.
    TitleInfo {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: Option<PathBuf>,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Package file to read instead of an emuMMC; repeat for several.
        #[arg(long)]
        package: Vec<PathBuf>,
        /// Only this application id (16 hex digits).
        #[arg(long)]
        app: Option<String>,
        /// Write each title's icon JPEG into this folder (owner-only; named by application, version
        /// and Control content id).
        #[arg(long)]
        icons_out: Option<PathBuf>,
    },
    /// Creates NSP files from a game installed in an emuMMC (NAND USER storage): content NCAs,
    /// ticket and certificate chain, with every NCA verified against its content id on the way.
    /// Read-only on the card; `--image` may be `card:LABEL`. One NSP per record unless `--combine`.
    NspExport {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Application id, or the title id of any of its records (hex).
        #[arg(long)]
        app: String,
        /// New folder for the NSPs (created owner-only; existing files are never overwritten).
        #[arg(long)]
        out: PathBuf,
        /// What to export: base, update, dlc, dlc:<title id> (comma separated), or all.
        #[arg(long, default_value = "all")]
        records: String,
        /// Put every selected record in one NSP.
        #[arg(long)]
        combine: bool,
        /// Export an NCA even if its hash does not match its content id (it is reported).
        #[arg(long)]
        allow_hash_mismatch: bool,
    },
    /// Read-only: lists what the SD side of an emuMMC holds (saves and content NCAs under the
    /// Nintendo folder) and checks each file's encryption header against the console's SD seed.
    /// Use the global --sd for the card root.
    SdLs {
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Also decrypt for real: parse every save, the SD content database, hash the N smallest
        /// NCAs against their content ids, and re-encrypt each save to compare bytes.
        #[arg(long)]
        verify: Option<usize>,
        /// Write a plain copy of one SD save (for example 8000000000000124) to --out, owner-only,
        /// so it can be studied with save-ls / save-read. Refuses an existing output file.
        #[arg(long)]
        decrypt_save: Option<String>,
        /// Where --decrypt-save writes the plain save (owner-only; an existing file is refused).
        #[arg(long)]
        out: Option<PathBuf>,
        /// The emuMMC NAND that holds the SD seed (`card:LABEL`, a device or an image).
        #[arg(long)]
        image: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
    },
    /// Manage the games on a card: plan, build, apply and finish every change (install, remove, move,
    /// repair, clean up, export, work queue). One command per MCP tool, with the same arguments and the
    /// same JSON; run `games --help` for the list and `games <command> --help` for an example.
    #[command(disable_help_flag = true)]
    Games {
        /// The games command and its flags (for example: install-plan --image card:SWITCHTEST ...).
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "COMMAND"
        )]
        args: Vec<String>,
    },
    /// Read-only plan of cloning a card to a new SD card: groups what is on the source card (a card by
    /// label, a folder of its files or a disk image) into plain categories with sizes, shows three
    /// destination layouts (A: partition-based emuMMC plus FAT32, B: file-based emuMMC on one FAT32
    /// partition, C: FAT32 files only) and whether the selection fits the destination (a card by label,
    /// an image file or `--to-size` bytes), with what to leave out when it does not. The same arguments
    /// and JSON as `games clone-plan` and the MCP tool `clone_plan`; run `games clone-plan --help` for
    /// every flag. Nothing is written to any card or device; the main card is refused as a destination.
    #[command(disable_help_flag = true)]
    ClonePlan {
        /// The flags of the plan (for example: --source card:SWITCHTEST --to-size 128000000000).
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "FLAGS"
        )]
        args: Vec<String>,
    },
    /// Looks for a newer version of this program and installs it. `--check` only looks (read-only):
    /// it prints the current and the latest version, the release notes and whether this copy can
    /// update itself. Without it the newer version is shown, confirmed (`--yes`, or a typed yes) and
    /// installed: the download is checked against the release's SHA-256 checksums, only the program
    /// file is replaced (never configs, the SD folder or your data), the old program is kept aside
    /// until the next start, and nothing that was downloaded is ever run. A copy installed by a
    /// package manager, or in a folder you cannot write to, is told what to do instead. The start-up
    /// check in the app can be switched off with the `update_check` setting.
    SelfUpdate {
        /// Only look for an update; install nothing.
        #[arg(long)]
        check: bool,
        /// Install without asking (needed when there is no terminal).
        #[arg(long)]
        yes: bool,
    },
    /// Runs a Model Context Protocol server on stdin/stdout (JSON-RPC 2.0, one message per line) so
    /// an AI agent can inspect cards and plan installs. Read-only unless `--allow-write` is given;
    /// writing tools build delta files (never a block device) and need a `confirm` value from the
    /// matching plan. Logs go to stderr only.
    Mcp {
        /// Also offer the write tools (listed in the long help; they need a `confirm` from the plan).
        #[arg(long, long_help = mcp_write_help())]
        allow_write: bool,
        /// A folder path arguments may point into (repeatable). Without any, only card:LABEL works.
        #[arg(long = "allow-root")]
        allow_root: Vec<PathBuf>,
        /// prod.keys to use when a call does not pass `keys`.
        #[arg(long)]
        keys: Option<PathBuf>,
        /// Label of the main card (never written).
        #[arg(long, default_value = "SWITCH SD")]
        main_label: String,
    },
    /// Read-only health audit of the update catalog: rates every source and alternate (ok, aging,
    /// stale, dead), flags sources without a healthy secondary and suggests active forks for stale
    /// ones. Needs network; set GITHUB_TOKEN to avoid the anonymous rate limit. Never edits the catalog.
    CatalogAudit {
        /// Catalog file to audit.
        #[arg(long, default_value = "configs/sources.defaults.json")]
        file: PathBuf,
        /// Also write the full result as JSON.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Skip the fork suggestions for stale sources.
        #[arg(long)]
        no_forks: bool,
        /// Only these source ids (comma separated).
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// Instead of the audit, print evidence for these owner/repo names (comma separated).
        #[arg(long, value_delimiter = ',')]
        detail: Vec<String>,
    },
    /// Read-only card health check: games with missing or leftover files, damaged files, empty
    /// folders, copies on both storages, a game move left half done (with plans to put it back or
    /// finish it), free space, a space map per game and a "what can I free" advisor. Use `--sd` for
    /// the memory card root. `--fix` lists the SAFE clean-ups; with `--delta-out` it also writes them as
    /// a delta file (never applied by this command). `--image` may be `card:LABEL`.
    CardHealth {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Hash this many of the smallest game files against their ids (0 = none).
        #[arg(long, default_value_t = 0)]
        verify: usize,
        /// Hash every game file (slow).
        #[arg(long)]
        verify_all: bool,
        /// A library index JSON (from library-scan) so the advisor knows what could be added again.
        #[arg(long)]
        library_index: Option<PathBuf>,
        /// List the SAFE clean-ups; with --delta-out also build them as a delta (never applied).
        #[arg(long)]
        fix: bool,
        /// Write the change as a delta file instead of changing the image (a card is never written by this).
        #[arg(long)]
        delta_out: Option<PathBuf>,
    },
    /// Read-only plan of moving a game between console storage and the memory card, per record
    /// (copy, content list, storage flip, delete, header field, menu flag). Each step is one the
    /// console performs itself (docs/FORMATS.md, lab round 7). Nothing is written. `--image` may be
    /// `card:LABEL`; `--sd` is the mounted memory card.
    MovePlan {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Title id of the game, its update or its extra content.
        #[arg(long)]
        title: String,
        /// nand (console storage) or sd (memory card).
        #[arg(long)]
        to: String,
    },
    /// Moves a game (base, update and extra content) between the console storage and the memory
    /// card the way the console does it: each file is copied with the destination's encryption and
    /// read back, the destination's content list gets the entry, the record flips, then the source
    /// files and entry go. Without `--apply --yes` it only plans. With `--delta-out FILE` the
    /// console-storage side runs on a copy-on-write overlay and is written as a DELTA (apply it with
    /// `delta-apply`); the memory card's files and list are changed directly on the mounted card
    /// (`--sd-root`, the main card is refused). After a delta that moves a game TO the console
    /// storage, run the same command again without `--delta-out` to delete the game's files from the
    /// memory card. Safe to run again after any interruption. `--image` may be `card:LABEL`.
    Move {
        /// The emuMMC to work on: `card:LABEL` for an attached card or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP (25165824 for an emuMMC image file; a `card:LABEL` uses its own).
        #[arg(long, default_value_t = 25165824)]
        base_offset: u64,
        /// Title id of the game, its update or its extra content.
        #[arg(long)]
        title: String,
        /// nand (console storage) or sd (memory card).
        #[arg(long)]
        to: String,
        /// Write for real (otherwise only the plan is shown).
        #[arg(long)]
        apply: bool,
        /// Confirms --apply.
        #[arg(long)]
        yes: bool,
        /// Write the console-storage side as a DELTA file instead of changing the image.
        #[arg(long)]
        delta_out: Option<PathBuf>,
        /// Fixed unix time for registration fields (reproducible runs, for tests).
        #[arg(long)]
        timestamp: Option<u32>,
        /// With --delta-out: also write a sparse image of the base pages this run read.
        #[arg(long)]
        minimal_image: Option<PathBuf>,
        /// The mounted memory card root (or a scratch copy of its folder layout); found from the
        /// card label when `--image` is `card:LABEL`.
        #[arg(long)]
        sd_root: Option<PathBuf>,
        /// Skip reading each copy back before the source is deleted (faster, trusts the write).
        #[arg(long)]
        fast: bool,
    },
    /// Gets a game out of a move that was left half done (an interrupted console move, a failed
    /// one, or a run of `move` that stopped). Name where the game should end up with `--choice`:
    /// `keep-on-console` or `finish-move-to-card` for a game the console records on its own storage
    /// (with copies left on the card), `keep-on-card` or `finish-move-to-console` for the opposite
    /// state. `card-health` lists the half moved games and the two choices for each; it cannot tell
    /// which way the move was heading, so you choose. Same engine and safety rules as `move`: files
    /// are only deleted after a verified copy exists on the storage that keeps the game.
    MoveRepair {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 25165824)]
        base_offset: u64,
        /// Title id of the game, its update or its extra content.
        #[arg(long)]
        title: String,
        /// Where the game should end up: keep-on-console, finish-move-to-card, keep-on-card or
        /// finish-move-to-console (`card-health` says which two fit the game). Without --apply --yes
        /// nothing is written. The older words forward and back are still accepted.
        #[arg(long, alias = "direction", value_name = "CHOICE")]
        choice: String,
        /// Write for real (without it only the plan is shown).
        #[arg(long)]
        apply: bool,
        /// Confirms --apply.
        #[arg(long)]
        yes: bool,
        /// Write the change as a delta file instead of changing the image (a card is never written by this).
        #[arg(long)]
        delta_out: Option<PathBuf>,
        /// Fixed unix time for registration fields (reproducible results, for tests).
        #[arg(long)]
        timestamp: Option<u32>,
        /// Write a small image holding only what changed (for tests and labs).
        #[arg(long)]
        minimal_image: Option<PathBuf>,
        /// The card's mounted SD side (found automatically for a `card:LABEL`).
        #[arg(long)]
        sd_root: Option<PathBuf>,
        /// Skip reading each copy back before the source is deleted (faster, trusts the write).
        #[arg(long)]
        fast: bool,
    },
    /// Adds work to the persistent queue: `--package` files to install and/or `--uninstall` title
    /// ids to remove, for one card (`--image card:LABEL` or an image file).
    QueueAdd {
        /// Queue file (default: $SWITCH_SD_MGR_QUEUE or ~/.switch-sd-mgr/queue.json).
        #[arg(long)]
        queue: Option<PathBuf>,
        /// The emuMMC every queued item works on: `card:LABEL` or an image file.
        #[arg(long)]
        image: String,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// The card's mounted SD side (found automatically for a `card:LABEL`).
        #[arg(long)]
        sd_root: Option<String>,
        /// A package to install (repeatable).
        #[arg(long)]
        package: Vec<PathBuf>,
        /// A title id to remove (repeatable).
        #[arg(long)]
        uninstall: Vec<String>,
        /// Install to the memory card instead of the console storage.
        #[arg(long)]
        to_sd: bool,
        /// Allow installing the same title and version again.
        #[arg(long)]
        reinstall: bool,
        /// Allow installing a patch that is not newer than the installed one.
        #[arg(long)]
        allow_downgrade: bool,
        /// Keep tickets when removing (default true).
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        keep_tickets: bool,
        /// Remove only the named title, not the whole game.
        #[arg(long)]
        no_cascade: bool,
        /// Run steps no console lab has confirmed yet.
        #[arg(long)]
        unverified_ok: bool,
    },
    /// Lists the persistent queue in plain words.
    QueueList {
        /// Queue file (default: ~/.switch-sd-mgr/queue.json).
        #[arg(long)]
        queue: Option<PathBuf>,
    },
    /// Runs the queue once: prepares every waiting step in a safe order (base before update before
    /// extra content; extra content removed before the update before the base) and stops at "ready to
    /// apply" with the delta files. Safe to run again after any stop. `--dry-run` plans only.
    /// `--apply --yes` also writes prepared deltas to the card with the same writer as `delta-apply`.
    QueueRun {
        /// Queue file (default: ~/.switch-sd-mgr/queue.json).
        #[arg(long)]
        queue: Option<PathBuf>,
        /// Plan only; write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Also write the prepared deltas to the card with the same writer as `delta-apply` (needs --yes).
        #[arg(long)]
        apply: bool,
        /// Confirms --apply: you agreed to writing the card.
        #[arg(long)]
        yes: bool,
    },
    /// Removes finished entries from the queue (everything with `--all`).
    QueueClear {
        /// Queue file (default: ~/.switch-sd-mgr/queue.json).
        #[arg(long)]
        queue: Option<PathBuf>,
        /// Remove every item, not only the finished ones.
        #[arg(long)]
        all: bool,
    },
    /// Compares two folders written by nand-snapshot: added, removed and changed files per partition.
    NandSnapshotDiff {
        /// The snapshot folder from before.
        #[arg(long)]
        before: PathBuf,
        /// The snapshot folder from after.
        #[arg(long)]
        after: PathBuf,
    },
    /// Compares two maps written by `nand-file-map`: added, removed and changed files.
    NandMapDiff {
        /// The file map from before.
        #[arg(long)]
        before: PathBuf,
        /// The file map from after.
        #[arg(long)]
        after: PathBuf,
    },
    /// Read-only: lists the USB cards attached now, by label, with a role (main card, test card,
    /// RCM loader). Use it instead of trusting a device letter, which changes on every replug.
    Cards {
        /// Label that marks the main card (default: SWITCH SD).
        #[arg(long, default_value = "SWITCH SD")]
        main_label: String,
    },
    /// Applies a delta file (built by `install --delta-out`) to the emuMMC partition of a card, or to the files of an
    /// emuMMC kept as files on the card (written through the card's normal mount: no administrator rights, the same gates,
    /// the files must be exactly the set the delta was built for). The only command that writes a card. Runs every gate first (USB disk, the delta's card label, never the
    /// main card, exactly one unmounted emuMMC partition, size, disk signature, first sector and
    /// partition table, every range still holding the old bytes, the delta's own hashes), saves an undo
    /// file, writes, and reads everything back. The write needs administrator rights: on Linux it runs
    /// without a password after the one-time `helper-install`, and otherwise (and on Windows and macOS)
    /// the operating system shows its own prompt. This program never asks for or handles a password.
    /// Use `--dry-run` to run every gate and write nothing.
    DeltaApply {
        /// The delta file.
        delta: PathBuf,
        /// Card label (default: the label named inside the delta).
        #[arg(long)]
        card: Option<String>,
        /// Where to save the undo file (default: ~/switch-sd-backups/deltas/undo-<time>-<delta name>).
        #[arg(long)]
        undo_out: Option<PathBuf>,
        /// Do not ask for the typed APPLY confirmation.
        #[arg(long)]
        yes: bool,
        /// Run every gate and report what would be written, without writing or asking for rights.
        #[arg(long)]
        dry_run: bool,
        /// Test only: apply to this regular image FILE, or to a COPY of a file-based emuMMC (a part file such as `eMMC/00`, or its
        /// folder), instead of a card (never a device).
        #[arg(long)]
        test_image: Option<PathBuf>,
        /// Label that marks the main card (default: SWITCH SD).
        #[arg(long, default_value = "SWITCH SD")]
        main_label: String,
    },
    /// Restores a card from an undo file written by `delta-apply` (the same gates and the same steps).
    DeltaUndo {
        /// The undo file.
        undo: PathBuf,
        /// The card, by label (`card:LABEL`).
        #[arg(long)]
        card: Option<String>,
        /// Where to write the undo file (default: ~/switch-sd-backups/deltas).
        #[arg(long)]
        undo_out: Option<PathBuf>,
        /// Confirms writing the undo file back to the card.
        #[arg(long)]
        yes: bool,
        /// Run every check but write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Use this image file instead of a card (tests only).
        #[arg(long)]
        test_image: Option<PathBuf>,
        /// Label of the main card, which is never written (default SWITCH SD).
        #[arg(long, default_value = "SWITCH SD")]
        main_label: String,
    },
    /// Internal: the elevated half of `delta-apply`. It re-runs every gate itself; do not call it by hand.
    #[command(hide = true)]
    ElevatedApply {
        /// The delta file.
        #[arg(long)]
        delta: PathBuf,
        /// The card, by label (`card:LABEL`).
        #[arg(long)]
        card: String,
        /// Label of the main card, which is never written (default SWITCH SD).
        #[arg(long, default_value = "SWITCH SD")]
        main_label: String,
        /// Where to write the undo file (default: ~/switch-sd-backups/deltas).
        #[arg(long)]
        undo_out: Option<PathBuf>,
        /// Where the elevated helper writes its result.
        #[arg(long)]
        result_file: Option<PathBuf>,
        /// Run every check but write nothing.
        #[arg(long)]
        dry_run: bool,
        /// The person confirmed the write.
        #[arg(long)]
        confirmed: bool,
        /// The user id that started the elevated helper.
        #[arg(long)]
        invoker_uid: Option<u32>,
    },
    /// Read-only: SHA-256 of a byte range of a file or device (default: all of it), failing loudly on a
    /// short or empty read. `--consistency N` (Linux) reads the range N times with direct I/O and reports
    /// whether every pass gives the same digest.
    DeviceHash {
        /// The device or image file to hash.
        path: PathBuf,
        /// Number of bytes (default: to the end).
        length: Option<u64>,
        /// Offset to start at.
        #[arg(long, default_value_t = 0)]
        start: u64,
        /// Read the range this many times with direct I/O and compare the digests (Linux).
        #[arg(long)]
        consistency: Option<usize>,
    },
    /// One-time setup of the passwordless card write on Linux. Run it once with sudo from your own
    /// account: it installs a root-owned copy of this program under /usr/local/lib/switch-sd-mgr, a sudo
    /// rule that lets your account run exactly that copy's card write step without a password (the rule
    /// is checked with visudo before it is activated, and removed again if sudo's own check fails), and
    /// the udev rule that lets your account read USB cards without rights. The card write step re-checks
    /// every safety rule itself. Windows and macOS need no setup: the operating system asks each time.
    /// Run it again after updating the program to refresh the installed copy. It also replaces the sudo
    /// rule of the removed shell helper and deletes that helper's root-owned scripts when it finds them;
    /// a sudo or udev file of the same name that this program did not write is never overwritten.
    HelperInstall {
        /// The account that may write cards without a password (default: the account that ran sudo).
        #[arg(long)]
        user: Option<String>,
        /// Do not install the read-only card reader access rule.
        #[arg(long)]
        no_udev_rule: bool,
    },
    /// Removes what `helper-install` put in place: the sudo rule first, then the root-owned copy and the
    /// udev rule. Files this program did not write are left alone. Run it with sudo.
    HelperUninstall,
    /// Shows how a card write will be authorised on this computer: whether the passwordless helper is
    /// installed, whether its protocol is current for this program (a rebuild alone never makes it stale),
    /// whether it works without a password, whether the card reader access rule is installed, and the one
    /// command to run when something is missing or the helper must be installed again. Needs no rights and
    /// changes nothing.
    HelperStatus,
    /// Prints this copy's card helper protocol number and the exact entry points it offers. The program asks the
    /// installed root-owned copy this to decide whether it is still current. Needs no rights and changes nothing.
    HelperProtocol,
    /// Copies an emuMMC image to a NEW file (never overwriting, owner-only, zero runs left sparse) after
    /// checking free space, then proves the copy identical by hashing both files. If a `SOURCE.sha256`
    /// file exists its first field is the expected hash. The source is only read; a copy that cannot be
    /// proven is deleted.
    ImageCopy {
        /// The image to copy.
        source: PathBuf,
        /// The new file to create (it must not exist).
        copy: PathBuf,
    },
    /// Read-only: compares an emuMMC image with the emuMMC partition (type 0xe0) of the attached card
    /// with this label, byte for byte (by SHA-256). Exit status 0 when identical, 1 when not.
    ImageVerify {
        /// The image to compare.
        #[arg(value_name = "IMAGE")]
        emummc_image: PathBuf,
        /// The card, by label (for example SWITCHTEST).
        #[arg(long)]
        card: String,
    },
    /// Read-only: checks overlays (.ovl) and homebrew (.nro) for the LNY2 marker Ultrahand uses to
    /// decide whether an overlay is compatible with Atmosphere 1.10+. Give a file or a folder
    /// (for example switch/.overlays on the card, or a downloaded release).
    OverlayCheck {
        /// The overlay or delta file to check.
        path: PathBuf,
    },
    /// Copies files out of the SYSTEM partition of a NAND image or device, read-only.
    NandExtract {
        /// The emuMMC to work on: `card:LABEL` for an attached card (never a device letter) or an image file.
        #[arg(long)]
        image: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// Byte offset of the GPP inside the image (a `card:LABEL` supplies its own).
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// Paths such as /save/8000000000000120 (repeatable).
        #[arg(long = "path", required = true)]
        paths: Vec<String>,
        /// BIS-encrypted FAT partition to read from: SYSTEM (default) or USER.
        #[arg(long, default_value = "SYSTEM")]
        partition: String,
        /// Folder the copies are written to (created if missing, owner-only).
        #[arg(long)]
        out: PathBuf,
    },
    /// Read-only comparison of two NAND/emuMMC images: which partitions and which SYSTEM files
    /// changed (for example before and after a firmware update).
    NandDiff {
        /// The image from before.
        #[arg(long)]
        before: PathBuf,
        /// The image from after.
        #[arg(long)]
        after: PathBuf,
        /// The console's prod.keys (never printed or logged).
        #[arg(long)]
        keys: PathBuf,
        /// GPP offset inside the "before" image, see nand-info --base-offset.
        #[arg(long, default_value_t = 0)]
        base_offset: u64,
        /// GPP offset inside the "after" source when it differs (for example a live card device).
        #[arg(long)]
        after_base_offset: Option<u64>,
        /// Skip the raw partition block comparison (reads far less); compare SYSTEM files only.
        #[arg(long)]
        files_only: bool,
    },
    /// Verified backups of the card's folders (read-only on the card).
    Backup {
        /// What to do (see the subcommands).
        #[command(subcommand)]
        action: BackupAction,
    },
    /// Inventory and compatibility audit of atmosphere/contents, with reversible quarantine.
    Contents {
        /// What to do (see the subcommands).
        #[command(subcommand)]
        action: ContentsAction,
    },
    /// Firmware catalog, comparison with the installed version, and verified download.
    Firmware {
        /// What to do (see the subcommands).
        #[command(subcommand)]
        action: FirmwareAction,
    },
    /// Dry run: resolve releases, show the chosen assets and what each archive contains.
    /// Downloads into the temp folder only; the SD and RCM roots are never touched.
    Plan {
        /// Source ids (see `check`).
        ids: Vec<String>,
    },
    /// Read-only SD card preflight (blank vs set-up card, health, leftovers). Never writes.
    Preflight {
        /// Folder or mount point to scan; defaults to the configured SD target.
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// Lists the packages installed on the card with their versions.
    List,
    /// Mirrors the files in Custom_stuff/ onto the SD folder (your own additions); nothing is downloaded.
    Sync,
}

#[derive(Subcommand)]
enum BackupAction {
    /// Copy the card's folders to a new folder with a SHA-256 manifest and verify the copy.
    Create {
        /// Destination folder (must be new or empty). Defaults to ~/switch-sd-backups/<timestamp>.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Also copy installed games under emuMMC/*/Nintendo (usually hundreds of GB).
        #[arg(long)]
        include_games: bool,
        /// Skip files larger than this many GiB (default 1).
        #[arg(long, default_value_t = 1)]
        max_file_gib: u64,
        /// Allow a backup that has less than the usual free-space headroom.
        #[arg(long)]
        force: bool,
        /// Only show what would be copied and whether it fits.
        #[arg(long)]
        dry_run: bool,
    },
    /// Re-hash every file of an existing backup against its manifest.
    Verify {
        /// The backup folder to check.
        dir: PathBuf,
    },
}

#[derive(Subcommand)]
enum ContentsAction {
    /// List every title folder (sysmodules, game mods, unknown) without changing anything.
    List,
    /// Check each sysmodule against the catalog and the target firmware and recommend an action.
    Audit {
        /// Firmware you plan to install (default: the newest in the catalog).
        #[arg(long)]
        target: Option<String>,
    },
    /// Switch entries off without deleting anything: autostart sysmodules lose their boot2
    /// flag, Home Menu mods move to atmosphere/contents_quarantine/.
    Quarantine {
        /// Title ids (16 hex digits) of the entries to switch off.
        title_ids: Vec<String>,
        /// Quarantine everything the audit recommends for a first boot on the target firmware.
        #[arg(long)]
        recommended: bool,
        /// Firmware the audit judges against (default: newest in the catalog).
        #[arg(long)]
        target: Option<String>,
        /// Confirm the change; without it only a plan is shown.
        #[arg(long)]
        yes: bool,
    },
    /// Undo a quarantine for the given title ids, or for every quarantined entry with --all.
    Restore {
        /// Title ids (16 hex digits) of the entries to switch back on.
        title_ids: Vec<String>,
        /// Restore every quarantined entry.
        #[arg(long)]
        all: bool,
        /// Confirm the change; without it only a plan is shown.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum FirmwareAction {
    /// List stable firmware releases from the catalog.
    List {
        /// How many releases to list.
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// GitHub repository to use instead of the default catalog.
        #[arg(long)]
        repo: Option<String>,
    },
    /// Compare the installed firmware with the catalog and quote Atmosphere's notes.
    Check {
        /// Firmware you plan to install (default: the newest in the catalog).
        #[arg(long)]
        target: Option<String>,
        /// Installed version, if you already know it (for example 21.2.0).
        #[arg(long)]
        installed: Option<String>,
        /// Whole-card device to read a partition-based emuMMC from (needs read access).
        #[arg(long)]
        disk: Option<PathBuf>,
        /// prod.keys path; defaults to <sd>/switch/prod.keys.
        #[arg(long)]
        keys: Option<PathBuf>,
        /// GitHub repository to use instead of the default catalog.
        #[arg(long)]
        repo: Option<String>,
    },
    /// Read the version of an unpacked firmware folder (default: SD/firmware), read-only.
    Inspect {
        /// Folder holding the firmware .nca files.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// prod.keys path; defaults to <sd>/switch/prod.keys.
        #[arg(long)]
        keys: Option<PathBuf>,
    },
}

#[derive(Serialize)]
struct CommandSummary<'a> {
    status: &'a str,
    message: &'a str,
    /// Errors only: what the failed command did not change.
    #[serde(skip_serializing_if = "Option::is_none")]
    still_safe: Option<&'a str>,
    /// Errors only: the usual next step.
    #[serde(skip_serializing_if = "Option::is_none")]
    what_to_do: Option<&'a str>,
}

fn workspace_has_seed_data(path: &Path) -> bool {
    path.join("configs").join("config.json").is_file()
        || path
            .join("build")
            .join("configs")
            .join("config.json")
            .is_file()
}

fn find_workspace(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        let path = path
            .canonicalize()
            .map_err(|e| format!("Unable to resolve workspace {}: {e}", path.display()));
        let path = path?;
        if !path.is_dir() {
            return Err(format!("Workspace is not a directory: {}", path.display()));
        }
        return Ok(path);
    }

    let executable_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let current_dir = std::env::current_dir().ok();
    for candidate in executable_dir.into_iter().chain(current_dir) {
        for ancestor in candidate.ancestors() {
            if workspace_has_seed_data(ancestor) {
                return Ok(ancestor.to_path_buf());
            }
        }
    }
    Err("Could not find a workspace; pass --workspace <PATH>".to_string())
}

fn build_state(
    workspace_root: PathBuf,
    sd_override: Option<PathBuf>,
    rcm_override: Option<PathBuf>,
) -> Result<lib::AppState, String> {
    let config_mgr = lib::core::config::ConfigManager::new(
        workspace_root.clone(),
        Some(workspace_root.join("configs")),
        Some(sd_override.unwrap_or_else(|| workspace_root.join("SD"))),
        Some(rcm_override.unwrap_or_else(|| workspace_root.join("RCMLoader"))),
        Some(workspace_root.join("Custom_stuff")),
    );
    let app_config =
        config_mgr
            .load_app_config()
            .unwrap_or_else(|_| lib::core::config::AppConfig {
                paths: HashMap::new(),
                network: HashMap::new(),
                smart_paths: HashMap::new(),
                archive_rules: lib::core::config::ArchiveRules::default(),
            });

    Ok(lib::AppState {
        operation: tokio::sync::Mutex::new(()),
        downloader: std::sync::Mutex::new(
            lib::core::downloader::Downloader::from_network_config(
                app_config
                    .network
                    .get("user_agent")
                    .and_then(|value| value.as_str()),
                &app_config.network,
            )
            .map_err(|error| error.to_string())?,
        ),
        config_mgr: std::sync::Mutex::new(config_mgr),
        app_config: std::sync::Mutex::new(app_config),
        portable_settings_path: workspace_root.join("switch-sd-updater_settings.json"),
        cached_updates: std::sync::Mutex::new(None),
    })
}

/// Resolves `card:LABEL` in the `--image` arguments to the card's device and emuMMC offset, so a
/// card is addressed by its label and never by a device letter that changes between plugs.
fn resolve_card_images(command: &mut Commands) -> Result<(), String> {
    fn resolve(image: &mut PathBuf, base_offset: &mut u64) -> Result<(), String> {
        let text = image.to_string_lossy().to_string();
        let Some(label) = lib::core::cards::card_ref(&text) else {
            // The files of a file-based emuMMC (a part file or its folder) read as BOOT0, BOOT1 and then the GPP at 8 MiB: that is the
            // offset unless the caller gave another one (0 and the image default mean "not given").
            if lib::core::nandstore::names_a_set(image)
                && matches!(*base_offset, 0 | lib::core::api::IMAGE_FILE_BASE_OFFSET)
            {
                *base_offset = lib::core::nandstore::GPP_OFFSET;
            }
            return Ok(());
        };
        let cards = lib::core::cards::list_cards("SWITCH SD").map_err(|e| e.to_string())?;
        let found = lib::core::cards::locate_nand(&cards, label).map_err(|e| e.to_string())?;
        eprintln!(
            "[card] {label}: {} ({}), base offset {}",
            found.device,
            found.kind.layout_code(),
            found.base_offset
        );
        let _ = CARD_LABEL.set(label.to_string());
        *image = PathBuf::from(found.device);
        if *base_offset == 0 {
            *base_offset = found.base_offset;
        }
        Ok(())
    }
    match command {
        Commands::NandPartition {
            image, base_offset, ..
        }
        | Commands::FirmwareBoot {
            image, base_offset, ..
        }
        | Commands::NandLs {
            image, base_offset, ..
        }
        | Commands::FatDump {
            image, base_offset, ..
        }
        | Commands::RepairContentFolders {
            image, base_offset, ..
        }
        | Commands::FirmwareInstall {
            image, base_offset, ..
        }
        | Commands::NandFileMap {
            image, base_offset, ..
        }
        | Commands::NandSnapshot {
            image, base_offset, ..
        }
        | Commands::InstalledTitles {
            image, base_offset, ..
        }
        | Commands::SdLs {
            image, base_offset, ..
        }
        | Commands::InstallPlan {
            image, base_offset, ..
        }
        | Commands::LibraryPlan {
            image, base_offset, ..
        }
        | Commands::UninstallPlan {
            image, base_offset, ..
        }
        | Commands::NspExport {
            image, base_offset, ..
        }
        | Commands::CardHealth {
            image, base_offset, ..
        }
        | Commands::MovePlan {
            image, base_offset, ..
        }
        | Commands::NandExtract {
            image, base_offset, ..
        } => resolve(image, base_offset),
        Commands::NandInfo {
            image: Some(image),
            base_offset,
            ..
        } => resolve(image, base_offset),
        Commands::LabCapture {
            image,
            base_offset,
            card_label,
            ..
        } => {
            *card_label = lib::core::cards::card_ref(&image.to_string_lossy()).map(str::to_string);
            if card_label
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(lib::core::lab::MAIN_CARD_LABEL))
            {
                return Err("Refusing the main card label: captures are for test cards".to_string());
            }
            resolve(image, base_offset)
        }
        Commands::TitleInfo {
            image: Some(image),
            base_offset,
            ..
        } => resolve(image, base_offset),
        // `install` and `uninstall` default their offset for image files, so a card reference
        // always takes the card's own offset.
        Commands::Install {
            image, base_offset, ..
        }
        | Commands::Uninstall {
            image, base_offset, ..
        }
        | Commands::Move {
            image, base_offset, ..
        }
        | Commands::MoveRepair {
            image, base_offset, ..
        } => {
            let card = lib::core::cards::card_ref(&image.to_string_lossy()).is_some();
            if card {
                let mut offset = 0;
                resolve(image, &mut offset)?;
                *base_offset = offset;
            } else {
                resolve(image, base_offset)?;
            }
            Ok(())
        }
        Commands::DeltaVerify { image, .. } => resolve(image, &mut 0),
        Commands::NandDiff {
            before,
            after,
            base_offset,
            after_base_offset,
            ..
        } => {
            resolve(before, base_offset)?;
            let mut after_offset = after_base_offset.unwrap_or(0);
            resolve(after, &mut after_offset)?;
            if after_offset != 0 {
                *after_base_offset = Some(after_offset);
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn print_package_report(report: &lib::core::nspfile::PackageReport) {
    println!(
        "{}  {}  {:.1} MB  shape {}",
        report.path,
        report
            .container
            .map_or("?", |c| if c == lib::core::nspfile::Container::Nsp {
                "NSP"
            } else {
                "XCI"
            }),
        report.size_bytes as f64 / 1e6,
        report.shape
    );
    println!(
        "  files {} (NCA {}, meta {}, compressed {}, tickets {}, certs {}){}",
        report.entries,
        report.nca_files,
        report.meta_ncas,
        report.compressed_files,
        report.ticket_files,
        report.certificate_files,
        if report.partitions.is_empty() {
            String::new()
        } else {
            format!(", partitions {}", report.partitions.join("/"))
        }
    );
    for meta in &report.metas {
        println!(
            "  {} {} v{}  requires system {}  related {}  {} contents",
            meta.meta_type_name,
            meta.title_id,
            meta.version,
            meta.required_system_version
                .map(lib::core::nspfile::system_version_text)
                .unwrap_or_else(|| "-".into()),
            meta.related_id.as_deref().unwrap_or("-"),
            meta.contents.len()
        );
    }
    for ticket in &report.tickets {
        println!(
            "  ticket {}  {}  {}  master key revision {:#04x}  rights id {}",
            ticket.name,
            ticket.signature_type,
            ticket.key_type,
            ticket.master_key_revision,
            ticket.rights_id
        );
    }
    if let Some(count) = report.title_key_ncas {
        println!(
            "  NCAs needing a title key: {count}; header read failures: {}",
            report.nca_header_failures.unwrap_or(0)
        );
    }
    for suffix in &report.other_suffixes {
        println!("  other .{} x{}", suffix.0, suffix.1);
    }
    for odd in &report.odd_entries {
        println!("  odd entry: {odd}");
    }
    for problem in &report.problems {
        println!("  problem: {problem}");
    }
}

fn print_survey(survey: &lib::core::nspfile::Survey) {
    println!("packages {} (failed {})", survey.packages, survey.failures);
    let value = serde_json::to_value(survey).unwrap_or_default();
    if let Some(map) = value.as_object() {
        for (name, facet) in map.iter().filter(|(_, v)| v.is_object()) {
            let counts: Vec<String> = facet
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            if !counts.is_empty() {
                println!("{name}: {}", counts.join(", "));
            }
        }
    }
    println!(
        "odd entries in {} packages; title-key NCAs in {} packages ({} without a ticket)",
        survey.packages_with_odd_entries,
        survey.packages_with_title_key_ncas,
        survey.title_key_ncas_without_ticket
    );
}

/// Walks `root` for packages and inspects each one (headers only). A bad file is recorded and the
/// walk continues; the JSON file is rewritten every 100 packages so an interrupted run keeps its work.
#[allow(clippy::too_many_arguments)]
fn run_install(
    image: &std::path::Path,
    keys_path: &std::path::Path,
    base: u64,
    packages: &[PathBuf],
    reinstall: bool,
    allow_downgrade: bool,
    keep_required_system_version: bool,
    apply: bool,
    mode: &DeltaMode,
) -> anyhow::Result<serde_json::Value> {
    use lib::core::{installer as inst, nand};
    anyhow::ensure!(!packages.is_empty(), "Give --package FILE");
    let keys = nand::Keys::load(keys_path)?;
    let overlay = if mode.delta_out.is_some() {
        Some(open_delta_overlay(image, base, mode)?)
    } else {
        inst::check_image_target(image)?;
        None
    };
    let target = match &overlay {
        Some(shared) => inst::Image::overlaid(image, base, &keys, shared),
        None => inst::Image::file(image, base, &keys),
    };
    let inventory = target.inventory()?;
    let plans = inst::plan_packages(&target, packages, reinstall, allow_downgrade, &inventory)?;
    let summary: Vec<serde_json::Value> = plans
        .iter()
        .map(|p| {
            serde_json::json!({
                "package": p.package.display().to_string(),
                "installable": p.plan.installable(),
                "titles": p.plan.titles.iter().map(|t| serde_json::json!({
                    "title": t.title_id, "version": t.version, "kind": t.kind, "action": t.action,
                    "steps": t.steps,
                })).collect::<Vec<_>>(),
                "refusals": p.plan.refusals,
                "warnings": p.plan.warnings,
                "bytes_to_copy": p.plan.bytes_to_copy,
            })
        })
        .collect();
    if let Some(bad) = plans.iter().find(|p| !p.plan.refusals.is_empty()) {
        anyhow::bail!(
            "{} is refused: {}",
            bad.package.display(),
            bad.plan
                .refusals
                .iter()
                .map(|r| format!("{:?}: {}", r.code, r.message))
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
    if !apply {
        return Ok(serde_json::json!({ "applied": false, "plans": summary }));
    }
    let mut work = Vec::new();
    for p in &plans {
        work.extend(inst::build_work(
            &p.package,
            &p.report,
            &p.plan,
            &inventory,
            &keys,
            inst::BuildOptions {
                keep_required_system_version,
            },
        )?);
    }
    anyhow::ensure!(!work.is_empty(), "nothing to install");
    let report = inst::apply_install(
        &target,
        &work,
        mode.timestamp.unwrap_or_else(inst::unix_now),
    )?;
    let mut result = serde_json::json!({ "applied": true, "plans": summary, "report": report });
    if let Some(shared) = &overlay {
        let names: Vec<String> = packages
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .collect();
        result["delta"] = finish_delta(
            shared,
            image,
            base,
            mode,
            format!("install {}", names.join(", ")),
        )?;
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn run_uninstall(
    image: &std::path::Path,
    keys_path: &std::path::Path,
    base: u64,
    title: &str,
    keep_tickets: bool,
    no_cascade: bool,
    apply: bool,
    unverified_ok: bool,
    mode: &DeltaMode,
) -> anyhow::Result<serde_json::Value> {
    use lib::core::{installer as inst, nand, uninstallplan as up};
    let id = u64::from_str_radix(title.trim_start_matches("0x"), 16)
        .map_err(|_| anyhow::anyhow!("--title must be 16 hex digits"))?;
    let keys = nand::Keys::load(keys_path)?;
    let overlay = if mode.delta_out.is_some() {
        Some(open_delta_overlay(image, base, mode)?)
    } else {
        inst::check_image_target(image)?;
        None
    };
    let target = match &overlay {
        Some(shared) => inst::Image::overlaid(image, base, &keys, shared),
        None => inst::Image::file(image, base, &keys),
    };
    let inventory = target.inventory()?;
    let plan = up::plan(
        &inventory,
        id,
        &up::UninstallOptions {
            keep_tickets,
            cascade: !no_cascade,
        },
    );
    if !apply {
        return Ok(serde_json::json!({ "applied": false, "plan": plan }));
    }
    let report = inst::apply_uninstall(
        &target,
        &plan,
        &inventory,
        unverified_ok,
        mode.timestamp.unwrap_or_else(inst::unix_now),
    )?;
    let mut result = serde_json::json!({ "applied": true, "plan": plan, "report": report });
    if let Some(shared) = &overlay {
        result["delta"] = finish_delta(shared, image, base, mode, format!("uninstall {title}"))?;
    }
    Ok(result)
}

/// `install --target sd`: content and the SD content database go to the SD card folder, the
/// records go to the emuMMC image (or a delta overlay) with storage id 5.
#[allow(clippy::too_many_arguments)]
fn run_install_sd(
    image: &std::path::Path,
    keys_path: &std::path::Path,
    base: u64,
    packages: &[PathBuf],
    reinstall: bool,
    allow_downgrade: bool,
    keep_required_system_version: bool,
    apply: bool,
    mode: &DeltaMode,
    sd_root: &std::path::Path,
) -> anyhow::Result<serde_json::Value> {
    use lib::core::{installer as inst, nand, sdinstall as sdi};
    anyhow::ensure!(!packages.is_empty(), "Give --package FILE");
    sdi::refuse_main_card(sd_root)?;
    let keys = nand::Keys::load(keys_path)?;
    let overlay = if mode.delta_out.is_some() {
        Some(open_delta_overlay(image, base, mode)?)
    } else {
        inst::check_image_target(image)?;
        None
    };
    let target = match &overlay {
        Some(shared) => inst::Image::overlaid(image, base, &keys, shared),
        None => inst::Image::file(image, base, &keys),
    };
    let sd = sdi::SdTarget::for_image(sd_root, &target)?;
    let inventory = sdi::inventory_with_sd(&target, &sd)?;
    let plans = sdi::plan_packages_sd(
        &target,
        sd_root,
        packages,
        reinstall,
        allow_downgrade,
        &inventory,
    )?;
    let summary: Vec<serde_json::Value> = plans
        .iter()
        .map(|p| {
            serde_json::json!({
                "package": p.package.display().to_string(),
                "installable": p.plan.installable(),
                "titles": p.plan.titles.iter().map(|t| serde_json::json!({
                    "title": t.title_id, "version": t.version, "kind": t.kind, "action": t.action,
                    "steps": t.steps,
                })).collect::<Vec<_>>(),
                "refusals": p.plan.refusals,
                "warnings": p.plan.warnings,
                "bytes_to_copy": p.plan.bytes_to_copy,
            })
        })
        .collect();
    if let Some(bad) = plans.iter().find(|p| !p.plan.refusals.is_empty()) {
        anyhow::bail!(
            "{} is refused: {}",
            bad.package.display(),
            bad.plan
                .refusals
                .iter()
                .map(|r| format!("{:?}: {}", r.code, r.message))
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
    if !apply {
        return Ok(serde_json::json!({ "applied": false, "target": "sd", "plans": summary }));
    }
    let mut work = Vec::new();
    for p in &plans {
        work.extend(inst::build_work(
            &p.package,
            &p.report,
            &p.plan,
            &inventory,
            &keys,
            inst::BuildOptions {
                keep_required_system_version,
            },
        )?);
    }
    anyhow::ensure!(!work.is_empty(), "nothing to install");
    sdi::mark_sd(&mut work);
    let report = sdi::apply_install_sd(
        &target,
        sd_root,
        &work,
        mode.timestamp.unwrap_or_else(inst::unix_now),
    )?;
    let mut result =
        serde_json::json!({ "applied": true, "target": "sd", "plans": summary, "report": report });
    if let Some(shared) = &overlay {
        let names: Vec<String> = packages
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .collect();
        result["delta"] = finish_delta(
            shared,
            image,
            base,
            mode,
            format!("install to the SD card {}", names.join(", ")),
        )?;
        result["sd_note"] = serde_json::json!(
            "The SD files and the SD content database are already written to the card folder; the emuMMC records only exist once the delta is applied"
        );
    }
    Ok(result)
}

/// `uninstall --sd-root`: removes SD-stored titles (records first, then the SD database entries and
/// the SD content files nothing else uses).
#[allow(clippy::too_many_arguments)]
fn run_uninstall_sd(
    image: &std::path::Path,
    keys_path: &std::path::Path,
    base: u64,
    title: &str,
    keep_tickets: bool,
    no_cascade: bool,
    apply: bool,
    unverified_ok: bool,
    mode: &DeltaMode,
    sd_root: &std::path::Path,
) -> anyhow::Result<serde_json::Value> {
    use lib::core::{installer as inst, nand, sdinstall as sdi, uninstallplan as up};
    sdi::refuse_main_card(sd_root)?;
    let id = u64::from_str_radix(title.trim_start_matches("0x"), 16)
        .map_err(|_| anyhow::anyhow!("--title must be 16 hex digits"))?;
    let keys = nand::Keys::load(keys_path)?;
    let overlay = if mode.delta_out.is_some() {
        Some(open_delta_overlay(image, base, mode)?)
    } else {
        inst::check_image_target(image)?;
        None
    };
    let target = match &overlay {
        Some(shared) => inst::Image::overlaid(image, base, &keys, shared),
        None => inst::Image::file(image, base, &keys),
    };
    let sd = sdi::SdTarget::for_image(sd_root, &target)?;
    let inventory = sdi::inventory_with_sd(&target, &sd)?;
    let plan = up::plan_for(
        &inventory,
        id,
        &up::UninstallOptions {
            keep_tickets,
            cascade: !no_cascade,
        },
        true,
    );
    if !apply {
        return Ok(serde_json::json!({ "applied": false, "target": "sd", "plan": plan }));
    }
    // The memory card's files are only deleted once the console-side change is really in effect: that
    // is now for an image file that is written directly, and never in the same run as a delta (which
    // is applied later, on another command). A removal with a delta goes through the app or the MCP
    // server: `uninstall_build`, `apply_delta`, then `uninstall_finish`.
    let cleanup = sdi::sd_cleanup_of(&plan, &inventory)?;
    if overlay.is_some() && cleanup.is_some() {
        anyhow::bail!(
            "removing a game stored on the memory card with --delta-out is not offered on the command line: the card's files may only be deleted after the delta has been applied. Use the app or the MCP server (uninstall_build, apply_delta, uninstall_finish), or run this on an image file without --delta-out"
        );
    }
    let timestamp = mode.timestamp.unwrap_or_else(inst::unix_now);
    let nand = inst::apply_uninstall(&target, &plan, &inventory, unverified_ok, timestamp)?;
    let sd_report = match &cleanup {
        Some(cleanup) => Some(sdi::finish_sd_cleanup(&sd, cleanup, timestamp)?),
        None => None,
    };
    let report = serde_json::json!({ "nand": nand, "sd": sd_report });
    let mut result =
        serde_json::json!({ "applied": true, "target": "sd", "plan": plan, "report": report });
    if let Some(shared) = &overlay {
        result["delta"] = finish_delta(
            shared,
            image,
            base,
            mode,
            format!("uninstall {title} from the SD card"),
        )?;
    }
    Ok(result)
}

fn library_config(
    workspace: &std::path::Path,
    config: Option<PathBuf>,
    roots: Vec<PathBuf>,
) -> Result<(lib::core::library::LibraryConfig, PathBuf), String> {
    use lib::core::library::LibraryConfig;
    let config_path = config.unwrap_or_else(|| workspace.join("configs").join("library.json"));
    let loaded = if roots.is_empty() {
        LibraryConfig::load(&config_path).map_err(|e| e.to_string())?
    } else {
        LibraryConfig::from_roots(&roots)
    };
    if loaded.sources.is_empty() {
        return Err(format!(
            "No library sources: pass --root FOLDER or create {}",
            config_path.display()
        ));
    }
    Ok((loaded, config_path))
}

#[derive(serde::Serialize)]
struct LibraryScanOutput {
    index: PathBuf,
    report: lib::core::library::ScanReport,
    applications: usize,
    titles: usize,
    issues: Vec<lib::core::library::LibraryIssue>,
}

#[allow(clippy::too_many_arguments)]
fn run_library_scan(
    workspace: &std::path::Path,
    config: Option<PathBuf>,
    roots: Vec<PathBuf>,
    keys_path: &std::path::Path,
    index: Option<PathBuf>,
    rescan: bool,
    limit: Option<usize>,
    folder: Option<String>,
    save_config: bool,
) -> Result<LibraryScanOutput, String> {
    use lib::core::library;
    let keys = lib::core::nand::Keys::load(keys_path).map_err(|e| e.to_string())?;
    let had_roots = !roots.is_empty();
    let (config, config_path) = library_config(workspace, config, roots)?;
    if save_config {
        if !had_roots {
            return Err("--save-config needs --root".into());
        }
        config.save(&config_path).map_err(|e| e.to_string())?;
        eprintln!(
            "[library] configuration written to {}",
            config_path.display()
        );
    }
    let index_path = index.unwrap_or_else(|| workspace.join("configs").join("library-index.json"));
    let progress = |p: &library::ScanProgress| {
        if p.phase == library::ScanPhase::Inspecting && p.done.is_multiple_of(25) {
            eprintln!("[library] {}/{} {}", p.done, p.total, p.source);
        }
    };
    let (index, report) = library::scan(
        &config,
        &index_path,
        &keys,
        &library::ScanOptions {
            rescan,
            limit,
            flush_every: 25,
            only_source: folder,
        },
        &library::ScanControl {
            cancel: None,
            progress: Some(&progress),
        },
    )
    .map_err(|e| e.to_string())?;
    let view = library::aggregate(&index, &library::priorities(&config));
    Ok(LibraryScanOutput {
        index: index_path,
        applications: view.apps.len(),
        titles: view.titles,
        issues: view.issues,
        report,
    })
}

fn print_library_scan(output: &LibraryScanOutput) {
    use std::collections::BTreeMap;
    for s in &output.report.sources {
        println!(
            "source {:<20} {:<10} {} package file(s){}{}",
            s.label,
            if !s.enabled {
                "disabled"
            } else if s.readable {
                "readable"
            } else {
                "UNREADABLE"
            },
            s.files_found,
            if s.skipped_folders > 0 {
                format!(", {} folder(s) skipped", s.skipped_folders)
            } else {
                String::new()
            },
            s.error
                .as_ref()
                .map_or(String::new(), |e| format!(" ({e})"))
        );
    }
    let r = &output.report;
    println!(
        "{} package(s) indexed: {} read, {} reused, {} failed, {} removed{} in {:.1}s",
        r.packages,
        r.inspected,
        r.reused,
        r.failed,
        r.removed,
        if r.cancelled { ", CANCELLED" } else { "" },
        r.elapsed_ms as f64 / 1000.0
    );
    println!(
        "{} application(s), {} title(s); index {}",
        output.applications,
        output.titles,
        output.index.display()
    );
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for i in &output.issues {
        *counts.entry(format!("{:?}", i.code)).or_default() += 1;
    }
    for (code, count) in counts {
        println!("  issue {code}: {count}");
    }
}

#[derive(serde::Serialize)]
struct LibraryPlanOutput {
    firmware: Option<String>,
    installed_applications: usize,
    library_applications: usize,
    plan: lib::core::library::LibraryPlan,
}

#[allow(clippy::too_many_arguments)]
fn run_library_plan(
    workspace: &std::path::Path,
    image: &std::path::Path,
    keys_path: &std::path::Path,
    base_offset: u64,
    config: Option<PathBuf>,
    roots: Vec<PathBuf>,
    index: Option<PathBuf>,
    sd_root: Option<PathBuf>,
    selection: (Vec<String>, Vec<String>, Vec<String>),
    flags: (bool, bool, bool, bool),
    storage: &str,
) -> Result<LibraryPlanOutput, String> {
    use lib::core::{api, library, nand};
    let (only, exclude, pin) = selection;
    let (include_dlc, include_installs, no_updates, no_deep) = flags;
    let keys = nand::Keys::load(keys_path).map_err(|e| e.to_string())?;
    let (config, _) = library_config(workspace, config, roots)?;
    let index_path = index.unwrap_or_else(|| workspace.join("configs").join("library-index.json"));
    if !index_path.exists() {
        return Err(format!(
            "No library index at {}: run library-scan first",
            index_path.display()
        ));
    }
    let index = library::LibraryIndex::load(&index_path).map_err(|e| e.to_string())?;
    let mut pins = std::collections::BTreeMap::new();
    for text in &pin {
        let (app, version) = text
            .split_once('=')
            .ok_or_else(|| format!("--pin wants APP=VERSION, not {text:?}"))?;
        pins.insert(
            app.trim().to_string(),
            version
                .trim()
                .parse()
                .map_err(|_| format!("{version:?} is not a patch version number"))?,
        );
    }
    let request = api::LibraryPlanRequest {
        only,
        exclude,
        pin: pins,
        include_dlc,
        include_installs,
        no_updates,
        storage: Some(storage.to_string()),
    };
    // The same code path as the API and the MCP tool: same inventory, same free space on both
    // storages, same policy (compressed packages are planned like plain ones).
    let view = api::library_plan_with(
        &api::LibraryPlanInputs {
            image,
            base_offset,
            label: None,
            keys: &keys,
            sd_root: sd_root.as_deref(),
            deep: !no_deep,
        },
        &index,
        &config,
        &request,
    )
    .map_err(|e| e.message)?;
    Ok(LibraryPlanOutput {
        firmware: view.firmware,
        installed_applications: view.installed_applications,
        library_applications: view.library_applications,
        plan: view.plan,
    })
}

fn print_library_plan(output: &LibraryPlanOutput) {
    use lib::core::library::{ActionKind, StorageChoice};
    use std::collections::BTreeMap;
    println!(
        "emuMMC: {} application(s), firmware {}; library: {} application(s)",
        output.installed_applications,
        output.firmware.as_deref().unwrap_or("unknown"),
        output.library_applications
    );
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for a in &output.plan.actions {
        let e = counts.entry(format!("{:?}", a.kind)).or_default();
        e.0 += 1;
        if a.selected {
            e.1 += 1;
        }
    }
    for (kind, (total, selected)) in &counts {
        println!("  {kind:<24} {total:>5} listed, {selected:>5} selected");
    }
    println!();
    for a in &output.plan.actions {
        if !a.selected
            && matches!(a.kind, ActionKind::Install | ActionKind::AddDlc)
            && counts[&format!("{:?}", a.kind)].0 > 25
        {
            continue; // long listings of unselected installs would drown the rest
        }
        let versions = match (a.from_version, a.to_version) {
            (Some(f), Some(t)) => format!("v{f} -> v{t}"),
            (None, Some(t)) => format!("v{t}"),
            _ => String::new(),
        };
        let storage = match a.storage {
            Some(StorageChoice::Sd) => "sd",
            Some(StorageChoice::Nand) => "nand",
            None => "-",
        };
        let verdict = match &a.verdict {
            Some(v) if v.installable => "ok".to_string(),
            Some(v) => format!("REFUSED: {}", v.refusals.join("; ")),
            None => "-".into(),
        };
        println!(
            "{} {:<22} {} {:<18} {:<5} {:>7} MiB  {}  {}{}",
            if a.selected { "*" } else { " " },
            format!("{:?}", a.kind),
            a.application_id,
            versions,
            storage,
            a.bytes >> 20,
            verdict,
            a.reason,
            a.package.as_ref().map_or(String::new(), |p| format!(
                "  [{} <- {}]",
                p.display_hint, p.source
            ))
        );
    }
    println!("\nqueue:");
    for step in &output.plan.queue {
        println!(
            "  {:>3}. {} {} title(s) {} MiB{}  {}",
            step.order,
            step.application_id,
            step.title_ids.len(),
            step.bytes >> 20,
            if step.installs_whole_package {
                " (the package holds more titles: all are installed)"
            } else {
                ""
            },
            step.package.path
        );
    }
    let t = &output.plan.totals;
    println!(
        "queued: {} install(s), {} update(s), {} DLC; NAND {} MiB, SD {} MiB; {} blocked",
        t.installs,
        t.updates,
        t.dlc,
        t.nand_bytes >> 20,
        t.sd_bytes >> 20,
        output.plan.blocked.len()
    );
    for w in &output.plan.warnings {
        println!("warning: {w}");
    }
}

/// One package's plan with the file it came from.
#[derive(serde::Serialize)]
struct PlannedPackage {
    path: String,
    error: Option<String>,
    plan: Option<lib::core::installplan::InstallPlan>,
}

/// Label of the card named by a `card:LABEL` argument (recorded in delta files).
static CARD_LABEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Options of a run that produces a delta file instead of writing the image.
#[derive(Default)]
struct DeltaMode {
    delta_out: Option<PathBuf>,
    minimal_image: Option<PathBuf>,
    timestamp: Option<u32>,
}

/// Opens the copy-on-write overlay for a delta run: the base is read-only and writes are limited
/// to the emuMMC's GPP.
fn open_delta_overlay(
    image: &std::path::Path,
    base: u64,
    mode: &DeltaMode,
) -> anyhow::Result<lib::core::overlay::OverlayShared> {
    use lib::core::overlay as ov;
    let out = mode
        .delta_out
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("--delta-out is missing"))?;
    anyhow::ensure!(!out.exists(), "{} already exists", out.display());
    let partitions = ov::gpp_partitions(image, base)?;
    let end = partitions
        .iter()
        .map(|p| p.start + p.len)
        .max()
        .ok_or_else(|| anyhow::anyhow!("no partitions found at offset {base}"))?;
    let spill = PathBuf::from(format!("{}.spill", out.display()));
    let mut device = ov::OverlayDevice::open(image, &spill, Some((base, end)))?;
    if mode.minimal_image.is_some() {
        device.track_reads();
    }
    Ok(ov::OverlayShared::new(device))
}

/// Exports the delta (and the minimal image when asked) after a successful run on an overlay.
fn finish_delta(
    shared: &lib::core::overlay::OverlayShared,
    image: &std::path::Path,
    base: u64,
    mode: &DeltaMode,
    description: String,
) -> anyhow::Result<serde_json::Value> {
    use lib::core::overlay as ov;
    let out = mode
        .delta_out
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("--delta-out is missing"))?;
    let meta = ov::DeltaMeta {
        target: ov::describe_target(image, CARD_LABEL.get().cloned(), base)?,
        partitions: ov::gpp_partitions(image, base)?,
        description,
        created: lib::core::installer::unix_now().into(),
    };
    let summary = shared.with(|d| d.export_delta(out, meta))?;
    let mut value = serde_json::json!({
        "path": out.display().to_string(),
        "ranges": summary.ranges,
        "bytes": summary.bytes,
        "pages_written": summary.pages_written,
        "pages_unchanged": summary.pages_unchanged,
        "note": "No device was written. Review it with delta-info, check it with delta-verify, then apply it with delta-apply",
    });
    if let Some(min) = &mode.minimal_image {
        let pages = shared.with(|d| d.write_read_pages_image(min))?;
        value["minimal_image"] =
            serde_json::json!({ "path": min.display().to_string(), "pages": pages });
    }
    Ok(value)
}

fn delta_info(file: &std::path::Path) -> anyhow::Result<serde_json::Value> {
    use lib::core::overlay as ov;
    let (manifest, _) = ov::read_manifest(file)?;
    let by_partition: serde_json::Map<String, serde_json::Value> = ov::classify(&manifest)
        .into_iter()
        .map(|(name, (ranges, bytes))| {
            (
                name,
                serde_json::json!({ "ranges": ranges, "bytes": bytes }),
            )
        })
        .collect();
    Ok(serde_json::json!({
        "file": file.display().to_string(),
        "kind": manifest.kind,
        "created": manifest.created,
        "tool": manifest.tool,
        "description": manifest.description,
        "target": manifest.target,
        "window": manifest.window,
        "ranges": manifest.ranges.len(),
        "bytes": manifest.total_bytes,
        "by_partition": by_partition,
        "first_offset": manifest.ranges.first().map(|r| r.offset),
        "last_end": manifest.ranges.last().map(|r| r.offset + r.length),
    }))
}

fn print_delta_info(value: &serde_json::Value) {
    println!("{}", value["file"].as_str().unwrap_or(""));
    println!(
        "  {} delta, {} range(s), {:.1} MiB, built by {}",
        value["kind"].as_str().unwrap_or("?"),
        value["ranges"],
        value["bytes"].as_f64().unwrap_or(0.0) / 1_048_576.0,
        value["tool"].as_str().unwrap_or("?")
    );
    println!("  {}", value["description"].as_str().unwrap_or(""));
    let t = &value["target"];
    println!(
        "  target: label {} ({}), {} bytes, disk signature {}, emuMMC offset {}",
        t["label"].as_str().unwrap_or("none"),
        t["source"].as_str().unwrap_or("?"),
        t["device_size"],
        t["mbr_signature"].as_str().unwrap_or("?"),
        t["base_offset"]
    );
    if let Some(parts) = value["by_partition"].as_object() {
        for (name, p) in parts {
            println!(
                "    {name:<12} {} range(s), {:.2} MiB",
                p["ranges"],
                p["bytes"].as_f64().unwrap_or(0.0) / 1_048_576.0
            );
        }
    }
    println!(
        "  apply with: switch-sd-mgr delta-apply <this file> (asks the operating system for administrator rights, or uses the card helper if you installed it)"
    );
}

/// Read-only check of a delta against a device or image. Returns the report and whether it is
/// ready to apply (or already applied).
fn delta_verify(
    file: &std::path::Path,
    image: &std::path::Path,
) -> anyhow::Result<(serde_json::Value, bool)> {
    use lib::core::overlay as ov;
    let (manifest, _) = ov::read_manifest(file)?;
    let now = ov::describe_target(image, None, manifest.target.base_offset)?;
    let t = &manifest.target;
    let identity = now.device_size == t.device_size
        && now.mbr_signature == t.mbr_signature
        && now.first_sector_sha256 == t.first_sector_sha256
        && now.layout == t.layout;
    let mut device =
        lib::core::nand::SplitImage::from_store(lib::core::nandstore::open_single_or_set(image)?);
    let check = if identity {
        Some(ov::check_delta(&manifest, &mut device)?)
    } else {
        None
    };
    let ready = check.as_ref().is_some_and(|c| c.ready());
    let applied = check.as_ref().is_some_and(|c| c.applied());
    Ok((
        serde_json::json!({
            "delta": file.display().to_string(),
            "identity_matches": identity,
            "device_size": { "delta": t.device_size, "now": now.device_size },
            "disk_signature": { "delta": t.mbr_signature, "now": now.mbr_signature },
            "check": check,
            "ready_to_apply": ready,
            "already_applied": applied,
        }),
        ready || applied,
    ))
}

#[allow(clippy::too_many_arguments)]
fn run_install_plan(
    image: &std::path::Path,
    keys_path: &std::path::Path,
    base_offset: u64,
    packages: &[PathBuf],
    roots: &[PathBuf],
    target: &str,
    reinstall: bool,
    allow_downgrade: bool,
    limit: Option<usize>,
) -> Result<Vec<PlannedPackage>, String> {
    use lib::core::{installplan as ip, nand, nspfile, titles};
    let keys = nand::Keys::load(keys_path).map_err(|e| e.to_string())?;
    let target = match target {
        "nand" => ip::Target::NandUser,
        "sd" => ip::Target::SdCard,
        other => return Err(format!("--target must be nand or sd, not {other}")),
    };
    let mut files: Vec<PathBuf> = packages.to_vec();
    let mut pending: Vec<PathBuf> = roots.to_vec();
    while let Some(dir) = pending.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            eprintln!("[plan] cannot read {}", dir.display());
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file()
                && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "nsp" | "xci" | "nsz" | "xcz"
                    )
                })
            {
                files.push(path);
            }
        }
    }
    files.sort();
    if let Some(limit) = limit {
        files.truncate(limit);
    }
    if files.is_empty() {
        return Err("Give --package FILE and/or --root FOLDER".into());
    }
    let source = nand::SplitImage::open(image).map_err(|e| e.to_string())?;
    let firmware = nand::read_firmware(source, base_offset, &keys, "install-plan")
        .map_err(|e| e.to_string())?
        .version
        .and_then(|v| ip::pack_firmware(&v.as_triplet()));
    let source = nand::SplitImage::open(image).map_err(|e| e.to_string())?;
    let raw = titles::load_from_system(source, base_offset, &keys).map_err(|e| e.to_string())?;
    let inventory = titles::inventory(&raw).map_err(|e| e.to_string())?;
    let ctx = ip::InstallContext {
        installed: &inventory,
        target,
        firmware,
        free_bytes: None,
        free_ticket_slots: Some(16000usize.saturating_sub(inventory.ticket_count + 1)),
        reinstall,
        allow_downgrade,
        compressed_supported: true,
    };
    eprintln!(
        "[plan] {} package(s) against {} installed application(s), firmware {}",
        files.len(),
        inventory.apps.len(),
        firmware.map_or("unknown".into(), ip::unpack_firmware)
    );
    let mut out = Vec::new();
    for (index, path) in files.iter().enumerate() {
        if index % 25 == 0 {
            eprintln!("[plan] {}/{}", index, files.len());
        }
        let entry = match nspfile::inspect(path, Some(&keys), true) {
            Ok(report) => PlannedPackage {
                path: path.display().to_string(),
                error: None,
                plan: Some(ip::plan(&report, &ctx)),
            },
            Err(error) => PlannedPackage {
                path: path.display().to_string(),
                error: Some(error.to_string()),
                plan: None,
            },
        };
        out.push(entry);
    }
    Ok(out)
}

fn print_title_infos(list: &[lib::core::titleinfo::TitleInfo]) {
    let mib = |bytes: u64| bytes as f64 / 1_048_576.0;
    for t in list {
        let name = if t.name.is_empty() {
            "(no metadata)"
        } else {
            t.name.as_str()
        };
        println!(
            "{}  {}  {}  v{}  [{}]",
            t.application_id,
            name,
            if t.publisher.is_empty() {
                String::new()
            } else {
                format!("by {}", t.publisher)
            },
            if t.display_version.is_empty() {
                "?"
            } else {
                t.display_version.as_str()
            },
            t.storage
        );
        println!(
            "    base {:.1} MiB, update {:.1} MiB{}, add-on content {:.1} MiB ({}), total {:.1} MiB",
            mib(t.sizes.base),
            mib(t.sizes.update),
            t.update_version
                .map_or(String::new(), |v| format!(" (v{v})")),
            mib(t.sizes.dlc),
            t.dlc_count,
            mib(t.sizes.total)
        );
        if let Some(icon) = &t.icon {
            println!(
                "    icon {} ({} bytes){}",
                icon.language,
                icon.bytes,
                icon.path
                    .as_ref()
                    .map_or(String::new(), |p| format!(" -> {p}"))
            );
        }
        if let Some(problem) = &t.problem {
            println!("    note: {problem}");
        }
    }
    println!("\n{} title(s)", list.len());
}

/// The memory card's mount point for a `card:LABEL` argument (the FAT partition with that label).
fn mount_for_label(label: &str) -> Option<PathBuf> {
    lib::core::cards::list_cards("SWITCH SD")
        .ok()?
        .iter()
        .flat_map(|c| c.partitions.iter())
        .find(|p| {
            p.label
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(label))
        })
        .and_then(|p| p.mounted_at.first().cloned())
        .map(PathBuf::from)
}

/// Opens the emuMMC read-only and, when the card root is known, the memory card (for the health
/// check and the move plan). The card root is `--sd`, or the mounted partition of `card:LABEL`.
fn sd_root_for(sd: Option<PathBuf>) -> Option<PathBuf> {
    sd.or_else(|| CARD_LABEL.get().and_then(|l| mount_for_label(l)))
}

#[allow(clippy::too_many_arguments)]
fn run_card_health(
    image: &std::path::Path,
    keys_path: &std::path::Path,
    base: u64,
    sd: Option<PathBuf>,
    verify: usize,
    library_index: Option<&std::path::Path>,
    fix: bool,
    delta_out: Option<&std::path::Path>,
) -> anyhow::Result<(
    lib::core::cardhealth::HealthReport,
    Option<serde_json::Value>,
)> {
    use lib::core::{cardhealth, installer as inst, nand};
    let keys = nand::Keys::load(keys_path)?;
    let sd_root = sd_root_for(sd);
    let library = match library_index {
        Some(path) => Some(serde_json::from_slice(&std::fs::read(path)?)?),
        None => None,
    };
    let target = inst::Image::file(image, base, &keys);
    let report = cardhealth::check(
        &target,
        sd_root.as_deref(),
        &cardhealth::HealthOptions {
            verify,
            library_index: library,
        },
    )?;
    let mut fixed = None;
    if fix && let Some(out) = delta_out {
        anyhow::ensure!(
            !report.safe_fixes.is_empty(),
            "there is nothing to clean up safely"
        );
        let mode = DeltaMode {
            delta_out: Some(out.to_path_buf()),
            ..Default::default()
        };
        let shared = open_delta_overlay(image, base, &mode)?;
        let overlaid = inst::Image::overlaid(image, base, &keys, &shared);
        let (bits, removed) = cardhealth::apply_safe_fixes(&overlaid, &report.safe_fixes)?;
        let mut value = finish_delta(
            &shared,
            image,
            base,
            &mode,
            "card health: safe clean-up".into(),
        )?;
        value["archive_bits_set"] = serde_json::json!(bits);
        value["empty_folders_removed"] = serde_json::json!(removed);
        fixed = Some(value);
    }
    Ok((report, fixed))
}

fn print_health(report: &lib::core::cardhealth::HealthReport, fixed: Option<&serde_json::Value>) {
    println!("{}\n", report.headline);
    for f in &report.findings {
        let mark = match f.severity {
            lib::core::cardhealth::Severity::Good => "OK     ",
            lib::core::cardhealth::Severity::Info => "info   ",
            lib::core::cardhealth::Severity::Advice => "advice ",
            lib::core::cardhealth::Severity::Warning => "WARNING",
            lib::core::cardhealth::Severity::Problem => "PROBLEM",
        };
        println!("[{mark}] {}", f.title);
        println!("          {}", f.what_happened);
        println!("          Still safe: {}", f.still_safe);
        println!("          Next: {}", f.what_to_do);
        for line in f.details.iter().take(5) {
            println!("            - {line}");
        }
    }
    println!("\nSpace");
    for s in &report.storage {
        println!(
            "  {:<16} games {:>8} MB, free {} of {} MB",
            s.storage,
            s.games_bytes >> 20,
            s.free_bytes.map_or("?".into(), |b| (b >> 20).to_string()),
            s.total_bytes.map_or("?".into(), |b| (b >> 20).to_string()),
        );
    }
    println!("  biggest games:");
    for e in report.space_map.iter().take(8) {
        println!(
            "    {}  {:>7} MB  ({}; {} update(s), {} extra)  {}",
            e.application_id,
            e.total_bytes >> 20,
            e.storage,
            e.updates,
            e.extra_content,
            if e.launched { "played" } else { "never played" }
        );
    }
    if !report.suggestions.is_empty() {
        println!("\nWhat you could free");
        for s in report.suggestions.iter().take(8) {
            println!(
                "  [{}] {} - {} MB: {}",
                s.risk,
                s.title,
                s.bytes_freed >> 20,
                s.why
            );
        }
    }
    for r in &report.repairs {
        println!(
            "\nChoice `{}` for {}{}: {}",
            r.choice,
            r.application_id,
            if r.safe { "" } else { " [not fully safe]" },
            r.summary
        );
        println!("  (move-repair --choice {} ...)", r.choice);
        for step in &r.steps {
            println!(
                "  {} {}",
                if step.lab_verified {
                    "[verified]  "
                } else {
                    "[unverified]"
                },
                step.description
            );
        }
        for note in &r.notes {
            println!("  note: {note}");
        }
    }
    if !report.safe_fixes.is_empty() {
        println!(
            "\nSafe clean-ups available: {} archive marker(s), {} empty folder(s) (use --fix --delta-out FILE)",
            report.safe_fixes.archive_bits.len(),
            report.safe_fixes.empty_hash_folders.len()
        );
    }
    if let Some(value) = fixed {
        println!("\nSafe clean-up delta written: {value}");
    }
    for note in &report.not_checked {
        println!("not checked: {note}");
    }
}

fn run_move_plan(
    image: &std::path::Path,
    keys_path: &std::path::Path,
    base: u64,
    sd: Option<PathBuf>,
    title: &str,
    to: &str,
) -> anyhow::Result<lib::core::moveplan::MovePlan> {
    use lib::core::{cardhealth::Storage, installer as inst, moveplan, nand, sdinstall};
    let keys = nand::Keys::load(keys_path)?;
    let target = inst::Image::file(image, base, &keys);
    let destination = match to {
        "nand" => Storage::Console,
        "sd" => Storage::Card,
        other => anyhow::bail!("--to must be nand or sd, not {other}"),
    };
    let id = u64::from_str_radix(title.trim_start_matches("0x"), 16)
        .map_err(|_| anyhow::anyhow!("--title must be 16 hex digits"))?;
    let sd_root = sd_root_for(sd);
    let (inventory, free) = match &sd_root {
        Some(root) => {
            let sd_target = sdinstall::SdTarget::for_image(root, &target)?;
            let inventory = sdinstall::inventory_with_sd(&target, &sd_target)?;
            let free = match destination {
                Storage::Console => target.user_free_bytes().ok(),
                Storage::Card => {
                    use lib::core::preflight::{SystemProbe, VolumeProbe};
                    SystemProbe.probe(root).free_bytes
                }
            };
            (inventory, free)
        }
        None => (
            target.inventory()?,
            target
                .user_free_bytes()
                .ok()
                .filter(|_| destination == Storage::Console),
        ),
    };
    Ok(moveplan::plan(&inventory, id, destination, free))
}

fn print_move_plan(plan: &lib::core::moveplan::MovePlan) {
    if let Some(app) = &plan.application_id {
        println!("Move {app} to the {}:", plan.to);
    }
    for (code, message) in &plan.refusals {
        println!("NOT OFFERED ({code:?}): {message}");
    }
    for r in &plan.records {
        println!(
            "  {} {} v{} from the {} ({} file(s), {} MB)",
            r.kind,
            r.title_id,
            r.version,
            r.from,
            r.files,
            r.bytes >> 20
        );
    }
    for step in &plan.steps {
        println!(
            "  {} {}",
            if step.lab_verified {
                "[verified]  "
            } else {
                "[unverified]"
            },
            step.description
        );
    }
    for w in &plan.warnings {
        println!("warning: {w}");
    }
}

/// `move` and `move-repair`: makes a game live entirely on one storage. `repair` is the direction of
/// a half-moved game (`choice`: where it should end up, see `cardhealth::parse_repair_choice`) and then `to` is ignored.
#[allow(clippy::too_many_arguments)]
fn run_move(
    image: &std::path::Path,
    keys_path: &std::path::Path,
    base: u64,
    sd_root: Option<PathBuf>,
    title: &str,
    to: Option<&str>,
    repair: Option<&str>,
    apply: bool,
    fast: bool,
    mode: &DeltaMode,
) -> anyhow::Result<serde_json::Value> {
    use lib::core::{
        cardhealth::{self, RepairDirection, Storage},
        installer as inst, moveplan, mover, nand,
        preflight::{SystemProbe, VolumeProbe},
        sdinstall as sdi,
    };
    let sd_root = sd_root_for(sd_root)
        .ok_or_else(|| anyhow::anyhow!("Give --sd-root (the mounted memory card)"))?;
    sdi::refuse_main_card(&sd_root)?;
    let keys = nand::Keys::load(keys_path)?;
    let overlay = if mode.delta_out.is_some() {
        Some(open_delta_overlay(image, base, mode)?)
    } else {
        None
    };
    let target = match &overlay {
        Some(shared) => inst::Image::overlaid(image, base, &keys, shared),
        None => inst::Image::file(image, base, &keys),
    };
    // Without a delta the console storage is only written when `image` is a plain writable file
    // (a rehearsal copy); a card is read-only here, which is enough to clean the memory card up
    // after a delta was applied.
    let nand_writable = overlay.is_some() || inst::check_image_target(image).is_ok();
    let sd = sdi::SdTarget::for_image(&sd_root, &target)?;
    let inventory = sdi::inventory_with_sd(&target, &sd)?;
    let id = u64::from_str_radix(title.trim_start_matches("0x"), 16)
        .map_err(|_| anyhow::anyhow!("--title must be 16 hex digits"))?;
    let timestamp = mode.timestamp.unwrap_or_else(inst::unix_now);
    let job = mover::MoveJob {
        image: &target,
        target: &sd,
        sd_root: &sd_root,
        timestamp,
        nand_writable,
    };
    let application = inventory
        .apps
        .iter()
        .find(|a| {
            a.records
                .iter()
                .any(|r| u64::from_str_radix(&r.title_id, 16).ok() == Some(id))
        })
        .ok_or_else(|| anyhow::anyhow!("{id:016x} is not installed"))?;
    let app_id = u64::from_str_radix(&application.application_id, 16)?;
    let mut extra = serde_json::Map::new();
    let destination = match (to, repair) {
        (Some(to), None) => match to {
            "nand" => Storage::Console,
            "sd" => Storage::Card,
            other => anyhow::bail!("--to must be nand or sd, not {other}"),
        },
        (_, Some(choice)) => {
            let inputs = cardhealth::gather(
                &target,
                Some(&sd_root),
                &cardhealth::HealthOptions::default(),
            )?;
            let half = cardhealth::detect_half_moves(&inputs)
                .into_iter()
                .find(|h| h.application_id == application.application_id)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "card-health finds no half-moved state for {} (use `move` for a normal move)",
                        application.application_id
                    )
                })?;
            let direction = cardhealth::parse_repair_choice(&half, choice)
                .map_err(|message| anyhow::anyhow!(message))?;
            let repair = cardhealth::repair_plan(&inputs, &half, direction).ok_or_else(|| {
                anyhow::anyhow!(
                    "some of the game's files exist on neither storage: no repair is possible from this card"
                )
            })?;
            extra.insert("evidence".into(), serde_json::json!(half.evidence));
            extra.insert("repair".into(), serde_json::to_value(&repair)?);
            let wanted = match direction {
                RepairDirection::RollForward => half.to,
                RepairDirection::RollBack => half.from,
            };
            if wanted == "memory card" {
                Storage::Card
            } else {
                Storage::Console
            }
        }
        (None, None) => anyhow::bail!("Give --to nand or --to sd"),
    };
    let free = match destination {
        Storage::Console => target.user_free_bytes().ok(),
        Storage::Card => SystemProbe.probe(&sd_root).free_bytes,
    };
    let mut plan = moveplan::plan(&inventory, id, destination, free);
    let pending = mover::pending(&job, app_id, destination)?;
    // A game whose records already flipped has nothing left to "move" but may still have leftovers.
    if !pending.is_empty() {
        plan.refusals
            .retain(|(code, _)| *code != moveplan::MoveRefusal::AlreadyThere);
    }
    let mut result = serde_json::json!({
        "applied": false,
        "application": application.application_id,
        "to": plan.to,
        "plan": plan,
        "pending": pending,
        "console_storage_writable": nand_writable,
    });
    result.as_object_mut().unwrap().extend(extra);
    if !apply {
        return Ok(result);
    }
    if !plan.refusals.is_empty() {
        anyhow::bail!(
            "refused: {}",
            plan.refusals
                .iter()
                .map(|(code, message)| format!("{code:?}: {message}"))
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
    anyhow::ensure!(
        !pending.is_empty(),
        "nothing to do: the game is already completely on the {}",
        plan.to
    );
    let report = mover::apply(
        &job,
        app_id,
        destination,
        &mover::MoveOptions {
            verify_readback: !fast,
        },
    )?;
    result["applied"] = serde_json::json!(true);
    result["report"] = serde_json::to_value(&report)?;
    if let Some(shared) = &overlay {
        result["delta"] = finish_delta(
            shared,
            image,
            base,
            mode,
            format!("move {} to the {}", application.application_id, plan.to),
        )?;
        result["next"] = serde_json::json!(if report.source_cleanup_pending {
            "Apply the delta with delta-apply, then run the same command again without --delta-out: it deletes the game's files from the memory card once they are safe on the console storage."
        } else {
            "Apply the delta with delta-apply. The memory card's files and list are already changed."
        });
    }
    Ok(result)
}

/// Prints queue progress to the terminal.
struct StderrProgress;

impl lib::core::api::Progress for StderrProgress {
    fn report(&self, event: &lib::core::api::ProgressEvent) {
        eprintln!("[{}] {}: {}", event.operation, event.stage, event.message);
    }
}

#[allow(clippy::too_many_arguments)]
fn queue_add(
    queue: Option<PathBuf>,
    image: &str,
    keys_path: &std::path::Path,
    sd_root: Option<String>,
    packages: &[PathBuf],
    uninstall: &[String],
    to_sd: bool,
    reinstall: bool,
    allow_downgrade: bool,
    keep_tickets: bool,
    cascade: bool,
    unverified_ok: bool,
) -> Result<Vec<u64>, lib::core::api::ApiError> {
    use lib::core::{api, nand, queue as q};
    let path = queue.unwrap_or_else(q::default_path);
    let keys = nand::Keys::load(keys_path)
        .map_err(|e| api::ApiError::invalid(format!("prod.keys could not be read: {e}")))?;
    if packages.is_empty() && uninstall.is_empty() {
        return Err(api::ApiError::invalid(
            "give --package FILE and/or --uninstall TITLE",
        ));
    }
    let spec = api::TargetSpec {
        image: image.to_string(),
        base_offset: None,
        keys: Some(keys_path.display().to_string()),
        sd_root,
    };
    let mut queue = q::Queue::load(&path)?;
    let mut ids = Vec::new();
    for package in packages {
        ids.push(queue.add_install(
            package,
            spec.clone(),
            Some(&keys),
            to_sd,
            reinstall,
            allow_downgrade,
        )?);
    }
    for title in uninstall {
        ids.push(queue.add_uninstall(title, spec.clone(), keep_tickets, cascade, unverified_ok)?);
    }
    queue.save(&path)?;
    Ok(ids)
}

fn print_queue_report(report: &lib::core::queue::RunReport) {
    for batch in &report.batches {
        println!(
            "{:<16} step(s) {:?}: {}",
            batch.outcome, batch.items, batch.summary
        );
    }
    for ready in &report.waiting_for_apply {
        println!(
            "READY TO APPLY (step(s) {:?}): {}\n  apply it with: switch-sd-mgr queue-run --apply --yes   (or: switch-sd-mgr delta-apply {})",
            ready.item_ids, ready.delta, ready.delta
        );
    }
    if !report.failed.is_empty() {
        println!(
            "needs attention: step(s) {:?} (see queue-list)",
            report.failed
        );
    }
    if report.cancelled {
        println!("stopped on request; run again to continue");
    }
    if report.finished {
        println!("Everything in the queue is done.");
    }
}

fn print_install_plans(plans: &[PlannedPackage]) {
    use std::collections::BTreeMap;
    let mut codes: BTreeMap<String, usize> = BTreeMap::new();
    let (mut installable, mut skipped, mut refused, mut unreadable) = (0, 0, 0, 0);
    for p in plans {
        let name = std::path::Path::new(&p.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        match (&p.plan, &p.error) {
            (_, Some(error)) => {
                unreadable += 1;
                println!("UNREADABLE  {name}: {error}");
            }
            (Some(plan), _) if !plan.refusals.is_empty() => {
                refused += 1;
                for r in &plan.refusals {
                    *codes.entry(format!("{:?}", r.code)).or_default() += 1;
                }
                println!(
                    "REFUSED     {name}: {}",
                    plan.refusals
                        .iter()
                        .map(|r| format!("{:?}", r.code))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            (Some(plan), _) if plan.installable() => {
                installable += 1;
                println!(
                    "installable {name}: {} title(s), {} MiB, {} ticket(s){}",
                    plan.titles.len(),
                    plan.bytes_to_copy >> 20,
                    plan.tickets_to_add,
                    if plan.warnings.is_empty() {
                        String::new()
                    } else {
                        format!(", {} warning(s)", plan.warnings.len())
                    }
                );
            }
            _ => {
                skipped += 1;
                println!("nothing new {name}");
            }
        }
    }
    println!(
        "\n{} installable, {} nothing new, {} refused, {} unreadable",
        installable, skipped, refused, unreadable
    );
    for (code, count) in codes {
        println!("  refusal {code}: {count}");
    }
}

fn run_package_survey(
    roots: &[PathBuf],
    keys: Option<&std::path::Path>,
    out: Option<&std::path::Path>,
    limit: Option<usize>,
    deep: bool,
) -> Result<lib::core::nspfile::Survey, String> {
    use lib::core::nspfile as nsp;
    if let Some(out) = out
        && out.exists()
    {
        return Err(format!("{} already exists", out.display()));
    }
    let keys = match keys {
        Some(path) => Some(lib::core::nand::Keys::load(path).map_err(|e| e.to_string())?),
        None => None,
    };
    let mut pending: Vec<PathBuf> = roots.to_vec();
    let mut found: Vec<PathBuf> = Vec::new();
    while let Some(dir) = pending.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            eprintln!("[survey] cannot read {}", dir.display());
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file()
                && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "nsp" | "xci" | "nsz" | "xcz"
                    )
                })
            {
                found.push(path);
            }
        }
    }
    found.sort();
    if let Some(limit) = limit {
        found.truncate(limit);
    }
    eprintln!(
        "[survey] {} package files below {} folder(s)",
        found.len(),
        roots.len()
    );
    let write = |survey: &nsp::Survey, files: &[serde_json::Value]| -> Result<(), String> {
        let Some(out) = out else { return Ok(()) };
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(out).map_err(|e| e.to_string())?;
        let document = serde_json::json!({ "summary": survey, "files": files });
        std::io::Write::write_all(
            &mut file,
            &serde_json::to_vec(&document).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    };
    let mut survey = nsp::Survey::default();
    let mut files: Vec<serde_json::Value> = Vec::new();
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    for (index, path) in found.iter().enumerate() {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            nsp::inspect(path, keys.as_ref(), deep).map_err(|e| format!("{e:#}"))
        }))
        .unwrap_or_else(|_| Err("internal error while parsing (panic)".to_string()));
        match outcome {
            Ok(report) => {
                survey.add_report(&report);
                files.push(serde_json::to_value(&report).unwrap_or_default());
            }
            Err(message) => {
                survey.add_failure(&message);
                files.push(
                    serde_json::json!({ "path": path.display().to_string(), "failure": message }),
                );
            }
        }
        if (index + 1) % 25 == 0 {
            eprintln!("[survey] {}/{}", index + 1, found.len());
        }
        if (index + 1) % 100 == 0 {
            write(&survey, &files)?;
        }
    }
    std::panic::set_hook(previous_hook);
    write(&survey, &files)?;
    Ok(survey)
}

fn save_mac_key(path: &std::path::Path) -> Result<[u8; 16], String> {
    let keys = lib::core::nand::Keys::load(path).map_err(|e| e.to_string())?;
    let key = keys.get("save_mac_key", 16).map_err(|e| e.to_string())?;
    key.try_into()
        .map_err(|_| "save_mac_key has the wrong length".to_string())
}

fn nand_report(
    image: Option<PathBuf>,
    sd: Option<PathBuf>,
    disk: Option<PathBuf>,
    keys: Option<PathBuf>,
    base_offset: u64,
) -> Result<lib::core::nand::FirmwareReport, String> {
    let keys_path = keys
        .or_else(|| sd.as_ref().map(|root| root.join("switch/prod.keys")))
        .ok_or("Give --keys, or --sd so switch/prod.keys can be used")?;
    let keys = lib::core::nand::Keys::load(&keys_path).map_err(|e| e.to_string())?;
    if let Some(image) = image {
        let source = lib::core::nand::SplitImage::open(&image).map_err(|e| e.to_string())?;
        return lib::core::nand::read_firmware(
            source,
            if base_offset == 0 && lib::core::nandstore::names_a_set(&image) {
                lib::core::nandstore::GPP_OFFSET
            } else {
                base_offset
            },
            &keys,
            &format!("NAND image {}", image.display()),
        )
        .map_err(|e| e.to_string());
    }
    let sd = sd.ok_or("Give --image, or --sd (and --disk for a partition-based emuMMC)")?;
    use lib::core::nandstore::{self as store, Discovery, NandKind};
    // The card's own files say where its emuMMC is; the markers in the folder, not its name, say which kind.
    let found = match store::discover(&sd, true) {
        Discovery::Found(found) => found,
        Discovery::Absent => {
            return Err(format!(
                "{} has no emuMMC (no emuMMC/emummc.ini, and no emuMMC files)",
                sd.display()
            ));
        }
        Discovery::Broken(error) => {
            return Err(format!(
                "The emuMMC on {} cannot be used: {error}",
                sd.display()
            ));
        }
    };
    if found.ini.enabled != Some(true) {
        return Err("emuMMC is disabled in emummc.ini".to_string());
    }
    match (found.kind, found.split) {
        (NandKind::SplitFiles, Some(layout)) => {
            let source = lib::core::nand::SplitImage::from_store(Box::new(
                store::SplitFiles::open(layout).map_err(|e| e.to_string())?,
            ));
            lib::core::nand::read_firmware(source, store::GPP_OFFSET, &keys, "file-based emuMMC")
                .map_err(|e| e.to_string())
        }
        _ => {
            let disk = disk.ok_or(
                "This emuMMC is partition-based: it lives on a raw partition, not in a folder. \
                 Give --disk <whole card device, e.g. /dev/sdc> and make sure you can read it.",
            )?;
            let sector = found.sector.ok_or("emummc.ini has no valid sector")?;
            let device = std::fs::File::open(&disk).map_err(|e| {
                format!(
                    "Unable to read {}: {e} (raw devices need read permission)",
                    disk.display()
                )
            })?;
            lib::core::nand::read_firmware(
                device,
                lib::core::nand::emummc_gpp_offset(sector),
                &keys,
                &format!(
                    "partition-based emuMMC at sector {sector:#x} on {}",
                    disk.display()
                ),
            )
            .map_err(|e| e.to_string())
        }
    }
}

fn downloader_for(state: &lib::AppState) -> Result<lib::core::downloader::Downloader, String> {
    let app_config = state.app_config.lock().unwrap();
    lib::core::downloader::Downloader::from_network_config(
        app_config
            .network
            .get("user_agent")
            .and_then(|value| value.as_str()),
        &app_config.network,
    )
    .map_err(|error| error.to_string())
}

/// Inventory plus network facts, judged for a target firmware. Shared by `contents audit` and
/// `contents quarantine --recommended`.
async fn audit_rows(
    state: &lib::AppState,
    target: Option<String>,
) -> Result<(String, Vec<serde_json::Value>), String> {
    use lib::core::contents as ct;
    use lib::core::firmware as fw;
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    let entries = ct::inventory(&sd_root).map_err(|e| e.to_string())?;
    let sources: Vec<lib::core::downloader::Source> = {
        let cm = state.config_mgr.lock().unwrap();
        let app_config = state.app_config.lock().unwrap();
        let path = cm.resolve_data_file(
            app_config.paths.get("sources_json").map(String::as_str),
            "sources.json",
        );
        serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
    };
    let ids: Vec<String> = sources.iter().map(|s| s.id.clone()).collect();
    let owners: Vec<(String, Vec<String>)> = sources
        .iter()
        .filter_map(|s| s.title_ids.clone().map(|t| (s.id.clone(), t)))
        .collect();
    let downloader = downloader_for(state)?;
    let releases = fw::releases_from_metadata(
        downloader
            .list_releases(fw::DEFAULT_FIRMWARE_REPO, 100)
            .await
            .map_err(|e| e.to_string())?,
    );
    let release = match &target {
        Some(v) => releases.iter().find(|r| &r.version == v),
        None => releases.first(),
    }
    .ok_or("Target firmware is not in the catalog")?;
    let (target_version, target_date) = (release.version.clone(), release.published.clone());

    let mut matched: Vec<(usize, String)> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.kind != ct::ContentKind::Sysmodule {
            continue;
        }
        // The package that ships the title id is authoritative; names are the fallback.
        let owner = ct::owner_by_title_id(&entry.title_id, &owners).or_else(|| {
            entry
                .name
                .as_deref()
                .and_then(|name| ct::match_catalog(name, &ids))
        });
        if let Some(id) = owner {
            matched.push((index, id.clone()));
        }
    }
    let mut unique: Vec<String> = matched.iter().map(|(_, id)| id.clone()).collect();
    unique.sort();
    unique.dedup();
    let plan = lib::plan_updates_logic(state, unique.clone()).await?;
    let rank = |verdict: &str| match verdict {
        "states_support" => 3,
        "released_after_firmware" => 2,
        _ => 1,
    };
    let today = lib::core::clock::today_local();
    let mut facts: std::collections::HashMap<String, ct::AuditInput> = Default::default();
    for id in &unique {
        let source = sources.iter().find(|s| &s.id == id).unwrap();
        let repos: Vec<String> = [
            source.source.as_ref().and_then(|d| d.repo.clone()),
            source.alt_source.as_ref().and_then(|d| d.repo.clone()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut best: Option<fw::Readiness> = None;
        for repo in &repos {
            let notes = downloader
                .recent_release_notes(repo, 4)
                .await
                .unwrap_or_default();
            let readiness =
                fw::assess_readiness(id, &notes, &target_version, target_date.as_deref());
            let better = best.as_ref().is_none_or(|b| {
                (rank(readiness.verdict), &readiness.published) > (rank(b.verdict), &b.published)
            });
            if better {
                best = Some(readiness);
            }
        }
        let months = best
            .as_ref()
            .and_then(|b| b.published.as_deref())
            .and_then(|d| {
                lib::core::clock::parse_date(d)
                    .map(|date| lib::core::clock::days_between(today, date) / 30)
            });
        let card_status = plan
            .iter()
            .find(|p| p["id"].as_str() == Some(id.as_str()))
            .and_then(|p| p["card"]["status"].as_str().map(str::to_string));
        facts.insert(
            id.clone(),
            ct::AuditInput {
                catalog_id: Some(id.clone()),
                card_status,
                readiness: best.as_ref().map(|b| b.verdict.to_string()),
                months_since_release: months,
                theme_guard: false,
            },
        );
    }
    let theme_guard = ct::theme_guard_active(&entries);
    let mut rows = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let mut info = matched
            .iter()
            .find(|(i, _)| *i == index)
            .and_then(|(_, id)| facts.get(id).cloned())
            .unwrap_or_default();
        info.theme_guard = theme_guard;
        let rec = ct::recommend(entry, &info);
        rows.push(serde_json::json!({
            "title_id": entry.title_id,
            "name": entry.name,
            "kind": entry.kind,
            "boot2_enabled": entry.boot2_enabled,
            "quarantined": entry.quarantined,
            "catalog_id": info.catalog_id,
            "card_status": info.card_status,
            "readiness": info.readiness,
            "months_since_release": info.months_since_release,
            "action": rec.action,
            "reason": rec.reason,
        }));
    }
    Ok((target_version, rows))
}

async fn run_contents_action(
    state: &lib::AppState,
    action: ContentsAction,
    json: bool,
) -> Result<i32, String> {
    use lib::core::contents as ct;
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    match action {
        ContentsAction::List => {
            let entries = ct::inventory(&sd_root).map_err(|e| e.to_string())?;
            if json {
                print_json(&entries);
            } else {
                for e in &entries {
                    println!(
                        "{}  {:12} {:24} boot2={} {}{} file(s) {} bytes",
                        e.title_id,
                        format!("{:?}", e.kind),
                        e.name.as_deref().unwrap_or("-"),
                        e.boot2_enabled,
                        if e.quarantined { "QUARANTINED " } else { "" },
                        e.files,
                        e.bytes
                    );
                }
            }
            Ok(0)
        }
        ContentsAction::Quarantine {
            mut title_ids,
            recommended,
            target,
            yes,
        } => {
            if recommended {
                let (_, rows) = audit_rows(state, target).await?;
                for row in rows {
                    if matches!(
                        row["action"].as_str(),
                        Some("disable_until_verified" | "firmware_sensitive")
                    ) && let Some(id) = row["title_id"].as_str()
                    {
                        title_ids.push(id.to_string());
                    }
                }
                title_ids.sort();
                title_ids.dedup();
            }
            run_contents_write(state, title_ids, yes, false, json).await
        }
        ContentsAction::Restore {
            mut title_ids,
            all,
            yes,
        } => {
            if all {
                title_ids.extend(
                    ct::inventory(&sd_root)
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .filter(|e| e.quarantined)
                        .map(|e| e.title_id),
                );
                title_ids.sort();
                title_ids.dedup();
                if title_ids.is_empty() {
                    println!("Nothing is quarantined.");
                    return Ok(0);
                }
            }
            run_contents_write(state, title_ids, yes, true, json).await
        }
        ContentsAction::Audit { target } => {
            let (target_version, rows) = audit_rows(state, target).await?;
            if json {
                print_json(&serde_json::json!({ "target": target_version, "entries": rows }));
            } else {
                println!("Audit of atmosphere/contents for firmware {target_version}:");
                for row in &rows {
                    println!(
                        "  {}  {:22} {:22} -> {}",
                        row["title_id"].as_str().unwrap_or("?"),
                        row["name"].as_str().unwrap_or("-"),
                        row["catalog_id"].as_str().unwrap_or("-"),
                        row["action"].as_str().unwrap_or("?")
                    );
                    println!("      {}", row["reason"].as_str().unwrap_or(""));
                }
            }
            Ok(0)
        }
    }
}

async fn run_contents_write(
    state: &lib::AppState,
    title_ids: Vec<String>,
    yes: bool,
    restore: bool,
    json: bool,
) -> Result<i32, String> {
    use lib::core::contents as ct;
    let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
    let verb = if restore { "restore" } else { "quarantine" };
    if title_ids.is_empty() {
        return Err(format!("Give at least one title id to {verb}"));
    }
    if !yes {
        println!(
            "Would {verb}: {}. Autostart flags are renamed and Home Menu mods are moved to atmosphere/contents_quarantine/; nothing is deleted. Re-run with --yes. Nothing was changed.",
            title_ids.join(", ")
        );
        return Ok(2);
    }
    let mut results = Vec::new();
    for id in &title_ids {
        let changed = if restore {
            ct::restore(&sd_root, id)
        } else {
            ct::quarantine(&sd_root, id)
        }
        .map_err(|e| e.to_string())?;
        results.push(serde_json::json!({ "title_id": id, "changed": changed }));
    }
    if json {
        print_json(&results);
    } else {
        for r in &results {
            println!(
                "{} {}: {}",
                verb,
                r["title_id"],
                if r["changed"] == true {
                    "done"
                } else {
                    "nothing to do"
                }
            );
        }
    }
    Ok(0)
}

async fn run_firmware_action(
    state: &lib::AppState,
    action: FirmwareAction,
    json: bool,
) -> Result<i32, String> {
    use lib::core::firmware as fw;
    let catalog = |repo: Option<String>| {
        let repo = repo.unwrap_or_else(|| fw::DEFAULT_FIRMWARE_REPO.to_string());
        async move {
            let downloader = downloader_for(state)?;
            let metadata = downloader
                .list_releases(&repo, 100)
                .await
                .map_err(|e| e.to_string())?;
            Ok::<_, String>((repo, fw::releases_from_metadata(metadata)))
        }
    };
    match action {
        FirmwareAction::List { limit, repo } => {
            let (repo, releases) = catalog(repo).await?;
            let shown: Vec<_> = releases.iter().take(limit).collect();
            if json {
                print_json(&serde_json::json!({ "repo": repo, "releases": shown }));
            } else {
                println!("Firmware catalog: {repo}");
                for release in shown {
                    println!(
                        "  {}  {}  {}",
                        release.version,
                        release.published.as_deref().unwrap_or("-"),
                        if release.sha256.is_some() {
                            "sha256 available"
                        } else {
                            "no digest"
                        }
                    );
                }
            }
            Ok(0)
        }
        FirmwareAction::Check {
            target,
            installed,
            disk,
            keys,
            repo,
        } => {
            let (repo, releases) = catalog(repo).await?;
            let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
            let (installed, installed_source) = match installed {
                Some(version) => (Some(version), "given on the command line".to_string()),
                None if disk.is_some() => {
                    let report = nand_report(None, Some(sd_root), disk, keys, 0)?;
                    (
                        report.version.as_ref().map(|v| v.as_triplet()),
                        report.source,
                    )
                }
                None => (
                    None,
                    "not provided (use --installed, or --disk for the emuMMC)".to_string(),
                ),
            };
            let assessment = fw::assess(installed.as_deref(), &releases);
            let newer: Vec<&str> = match &installed {
                Some(current) => releases
                    .iter()
                    .filter(|r| {
                        fw::compare_versions(&r.version, current)
                            == Some(std::cmp::Ordering::Greater)
                    })
                    .map(|r| r.version.as_str())
                    .collect(),
                None => Vec::new(),
            };
            let notes = downloader_for(state)?
                .recent_release_notes("Atmosphere-NX/Atmosphere", 6)
                .await
                .unwrap_or_default();
            let mut quoted = Vec::new();
            let mut highest: Option<String> = None;
            for (tag, body, _) in &notes {
                let (lines, top) = fw::support_notes(body);
                for line in lines {
                    quoted.push(serde_json::json!({ "release": tag, "line": line }));
                }
                if let Some(top) = top
                    && highest.as_deref().is_none_or(|h| {
                        fw::compare_versions(&top, h) == Some(std::cmp::Ordering::Greater)
                    })
                {
                    highest = Some(top);
                }
            }
            let target_release = match &target {
                Some(version) => releases
                    .iter()
                    .find(|r| Some(version.as_str()) == Some(r.version.as_str())),
                None => releases.first(),
            };
            let target_version = target_release.map(|r| r.version.clone());
            let target_date = target_release.and_then(|r| r.published.clone());
            let mut readiness = Vec::new();
            if let Some(version) = &target_version {
                let downloader = downloader_for(state)?;
                for (name, repo) in fw::FIRMWARE_SENSITIVE_TOOLS {
                    let notes = downloader
                        .recent_release_notes(repo, 4)
                        .await
                        .unwrap_or_default();
                    readiness.push(fw::assess_readiness(
                        name,
                        &notes,
                        version,
                        target_date.as_deref(),
                    ));
                }
            }
            let value = serde_json::json!({
                "target": target_version,
                "target_published": target_date,
                "tool_readiness": readiness,
                "readiness_note": "states_support: release notes name the target or newer. released_after_firmware: published after the firmware, no explicit statement. predates_firmware: nothing states support; verify on the console (sys-patch patches dynamically per its README, so check its overlay after the update).",
                "catalog": repo,
                "installed": assessment.installed,
                "installed_source": installed_source,
                "latest": assessment.latest,
                "status": assessment.status,
                "releases_behind": assessment.releases_behind,
                "newer_releases": newer,
                "atmosphere_latest": notes.first().map(|(tag, _, _)| tag.clone()),
                "atmosphere_notes_mention_up_to": highest,
                "atmosphere_notes": quoted,
                "caution": "Compatibility is quoted from Atmosphere's release notes, not guaranteed. Update Atmosphere and Hekate first, update firmware on the emuMMC, and keep a verified backup.",
            });
            if json {
                print_json(&value);
            } else {
                println!(
                    "Installed: {}  ({})",
                    value["installed"].as_str().unwrap_or("unknown"),
                    installed_source
                );
                println!(
                    "Latest in catalog: {}  status: {}  ({} release(s) newer)",
                    value["latest"].as_str().unwrap_or("unknown"),
                    assessment.status,
                    assessment.releases_behind
                );
                if let Some(top) = &highest {
                    println!(
                        "Atmosphere {} release notes mention firmware up to {top}",
                        value["atmosphere_latest"].as_str().unwrap_or("?")
                    );
                }
                println!("{}", value["caution"].as_str().unwrap_or(""));
                if let Some(version) = value["target"].as_str() {
                    println!("\nReadiness of firmware-sensitive tools for {version}:");
                    for item in &readiness {
                        println!(
                            "  {:30} {:12} {:10} {}",
                            item.tool,
                            item.latest,
                            item.published.as_deref().unwrap_or("-"),
                            item.verdict
                        );
                    }
                    println!("{}", value["readiness_note"].as_str().unwrap_or(""));
                }
            }
            Ok(0)
        }
        FirmwareAction::Inspect { dir, keys } => {
            let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
            let dir = dir.unwrap_or_else(|| sd_root.join("firmware"));
            let keys_path = keys.unwrap_or_else(|| sd_root.join("switch/prod.keys"));
            let keys = lib::core::nand::Keys::load(&keys_path).map_err(|e| e.to_string())?;
            let report = lib::core::nand::read_firmware_from_folder(&dir, &keys)
                .map_err(|e| e.to_string())?;
            if json {
                print_json(&report);
            } else {
                println!("{}", report.source);
                match &report.version {
                    Some(v) => println!("Firmware: {}", v.as_triplet()),
                    None => println!("Firmware: not readable"),
                }
                println!(
                    "{} NCA(s) scanned, {} decrypted. {}",
                    report.nca_files_scanned, report.nca_headers_decrypted, report.note
                );
                for error in &report.archive_errors {
                    println!("  {error}");
                }
            }
            Ok(if report.version.is_some() { 0 } else { 1 })
        }
    }
}

/// The shared body of `delta-apply` and `delta-undo`: returns the report and the card label used.
#[allow(clippy::too_many_arguments)]
fn run_delta_apply(
    delta: &std::path::Path,
    card: Option<String>,
    undo_out: Option<PathBuf>,
    yes: bool,
    dry_run: bool,
    test_image: Option<PathBuf>,
    main_label: &str,
    json: bool,
) -> Result<(lib::core::deltaapply::ApplyReport, Option<String>), lib::platform::GateError> {
    use lib::core::{cardapply, deltaapply};
    use lib::platform::{GateCode, GateError};
    let (manifest, _) = deltaapply::load_delta(delta)?;
    let label = card.or_else(|| manifest.target.label.clone());
    let undo = if dry_run {
        None
    } else {
        Some(
            undo_out
                .or_else(|| cardapply::default_undo_path(delta))
                .ok_or_else(|| {
                    GateError::new(GateCode::UndoPath, "no undo file path (set --undo-out)")
                })?,
        )
    };
    if let Some(parent) = undo.as_ref().and_then(|u| u.parent()) {
        std::fs::create_dir_all(parent).map_err(|e| {
            GateError::new(
                GateCode::UndoPath,
                format!("cannot create {}: {e}", parent.display()),
            )
        })?;
    }
    if let Some(image) = test_image {
        let report = deltaapply::apply_delta_to_file(delta, &image, undo.as_deref(), dry_run)?;
        return Ok((report, label));
    }
    let label_text = label.clone().ok_or_else(|| {
        GateError::new(
            GateCode::DeltaHasNoLabel,
            "the delta does not name a card label (it was built for an image file)",
        )
    })?;
    let mut request = cardapply::request(delta, &label_text, undo, dry_run);
    request.main_label = main_label.to_string();
    let mut confirm = |plan: &cardapply::CardWritePlan| -> bool {
        if yes {
            return true;
        }
        if json {
            return false;
        }
        println!(
            "Disk {} ({}) | emuMMC partition bytes {}:{}",
            plan.disk,
            plan.model.clone().unwrap_or_default(),
            plan.emummc_window[0],
            plan.emummc_window[1]
        );
        println!(
            "kind: {}  ranges: {}  bytes: {}",
            plan.kind, plan.ranges, plan.bytes
        );
        println!("description: {}", plan.description);
        if let Some(undo) = &plan.undo_file {
            println!("Undo file: {undo}");
        }
        print!("Type APPLY to continue: ");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).is_ok() && answer.trim() == "APPLY"
    };
    let forced = std::env::var("SWITCH_SD_MGR_ELEVATE").ok();
    let report = cardapply::delta_apply(&request, &mut confirm, forced.as_deref())?;
    Ok((report, label))
}

fn print_apply_report(
    report: &lib::core::deltaapply::ApplyReport,
    label: Option<&str>,
    undo: bool,
) {
    use lib::core::deltaapply::ApplyStatus;
    match report.status {
        ApplyStatus::Applied => {
            println!(
                "VERIFIED: {} range(s), {} bytes written and read back.",
                report.ranges, report.bytes
            );
            if let Some(file) = &report.undo_file {
                println!("Undo file: {file}");
                if !undo {
                    println!(
                        "To restore the card:  switch-sd-mgr delta-undo \"{file}\" --card {}",
                        label.unwrap_or("LABEL")
                    );
                }
            }
        }
        ApplyStatus::AlreadyApplied => {
            println!("Already applied: every range holds the new bytes. Nothing to do.");
        }
        ApplyStatus::DryRun => println!(
            "Dry run: every gate passed and nothing was written. It would write {} range(s), {} bytes, inside the emuMMC window {:#x}..{:#x}.",
            report.ranges, report.bytes, report.window[0], report.window[1]
        ),
    }
}

fn print_json<T: Serialize>(value: &T) {
    println!(
        "{}",
        serde_json::to_string_pretty(value)
            .unwrap_or_else(|_| "{\"status\":\"serialization_error\"}".to_string())
    );
}

fn print_summary(json: bool, status: &str, message: &str) {
    if status == "error" {
        let plain = lib::core::api::plain_from_message(message);
        print_plain_error(json, message, &plain.still_safe, &plain.what_to_do);
    } else if json {
        print_json(&CommandSummary {
            status,
            message,
            still_safe: None,
            what_to_do: None,
        });
    } else {
        println!("[{status}] {message}");
    }
}

/// Prints an error in the three parts every message to a person has: what happened, what is still safe
/// and what to do. With `--json` the same parts go to standard output next to `status` and `message`.
fn print_plain_error(json: bool, message: &str, still_safe: &str, what_to_do: &str) {
    if json {
        print_json(&CommandSummary {
            status: "error",
            message,
            still_safe: Some(still_safe),
            what_to_do: Some(what_to_do),
        });
    } else {
        eprintln!("[ERROR] {message}");
        eprintln!("[SAFE] {still_safe}");
        eprintln!("[NEXT] {what_to_do}");
    }
}

/// The error of a refused or failed card write, in the same three parts.
fn print_gate_error(json: bool, error: lib::platform::GateError) {
    let code = error.code;
    let api_error = lib::core::api::gate_error(error, None);
    let plain = api_error.plain();
    if json {
        print_json(&serde_json::json!({
            "status": "error",
            "code": code,
            "message": plain.what_happened,
            "still_safe": plain.still_safe,
            "what_to_do": plain.what_to_do,
        }));
    } else {
        eprintln!("[ERROR] {}", plain.what_happened);
        eprintln!("[SAFE] {}", plain.still_safe);
        eprintln!("[NEXT] {}", plain.what_to_do);
    }
}

#[allow(clippy::too_many_arguments)]
fn delta_apply_command(
    delta: PathBuf,
    card: Option<String>,
    undo_out: Option<PathBuf>,
    yes: bool,
    dry_run: bool,
    test_image: Option<PathBuf>,
    main_label: &str,
    json: bool,
) -> i32 {
    let is_undo = delta
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with("undo-"));
    match run_delta_apply(
        &delta, card, undo_out, yes, dry_run, test_image, main_label, json,
    ) {
        Ok((report, label)) => {
            if json {
                print_json(&report);
            } else {
                print_apply_report(&report, label.as_deref(), is_undo);
            }
            0
        }
        Err(error) => {
            print_gate_error(json, error);
            1
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn elevated_apply_command(
    delta: PathBuf,
    card: String,
    main_label: String,
    undo_out: Option<PathBuf>,
    result_file: Option<PathBuf>,
    dry_run: bool,
    confirmed: bool,
    invoker_uid: Option<u32>,
) -> i32 {
    if !dry_run && !confirmed {
        eprintln!("REFUSED: elevated-apply is an internal step; use delta-apply");
        return 2;
    }
    #[cfg(unix)]
    let uid = lib::platform::elevate::invoker_uid(invoker_uid);
    #[cfg(not(unix))]
    let uid = {
        let _ = invoker_uid;
        None
    };
    let request = lib::core::cardapply::ApplyRequest {
        delta,
        card: lib::core::cardapply::CardArg(card),
        undo_out,
        dry_run,
        main_label,
        invoker_uid: uid,
    };
    lib::core::cardapply::elevated_main(&request, result_file.as_deref())
}

fn device_hash_command(
    path: PathBuf,
    length: Option<u64>,
    start: u64,
    consistency: Option<usize>,
    json: bool,
) -> i32 {
    let result = (|| -> Result<(), String> {
        if let Some(passes) = consistency {
            #[cfg(target_os = "linux")]
            {
                let length = length.ok_or("--consistency needs a LENGTH")?;
                let digests =
                    lib::platform::rawio::consistency_digests(&path, start, length, passes)
                        .map_err(|e| e.to_string())?;
                let same = digests.windows(2).all(|w| w[0] == w[1]);
                println!(
                    "{} pass digests: {:?} {}",
                    path.display(),
                    digests,
                    if same {
                        "CONSISTENT"
                    } else {
                        "INCONSISTENT READS"
                    }
                );
                if !same {
                    return Err("inconsistent reads: the card or the reader returns different bytes for the same place".into());
                }
                return Ok(());
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (passes, length, start, &path);
                return Err("--consistency (direct I/O) is only available on Linux".into());
            }
        }
        let (digest, count) =
            lib::core::deltaapply::hash_path_range(&path, start, length).map_err(|e| e.message)?;
        if json {
            print_json(&serde_json::json!({"sha256": digest, "bytes": count}));
        } else {
            println!("{digest} {count}");
        }
        Ok(())
    })();
    match result {
        Ok(()) => 0,
        Err(error) => {
            let plain = lib::core::api::plain_from_message(&error);
            print_plain_error(json, &error, &plain.still_safe, &plain.what_to_do);
            1
        }
    }
}

fn helper_install_command(user: Option<String>, no_udev_rule: bool, json: bool) -> i32 {
    use lib::platform::helper;
    if !cfg!(target_os = "linux") {
        let message = "Nothing to install: on this computer the operating system asks for administrator rights each time a card is written.";
        if json {
            print_json(&serde_json::json!({"status": "ok", "message": message}));
        } else {
            println!("{message}");
        }
        return 0;
    }
    let result = (|| -> Result<helper::InstallReport, String> {
        let user = helper::invoking_user(user.as_deref())?;
        let source = helper::running_program().map_err(|e| e.to_string())?;
        helper::install(
            &helper::Paths::system(),
            &helper::RealSystem,
            &helper::InstallOptions {
                user,
                source,
                udev_rule: !no_udev_rule,
                set_owner: true,
            },
        )
    })();
    match result {
        Ok(report) => {
            if json {
                print_json(&serde_json::json!({"status": "ok", "helper": report}));
            } else {
                println!("Installed the card helper for {}.", report.user);
                println!("  root-owned program: {}", report.helper_binary);
                println!("  sudo rule:          {}", report.sudoers_file);
                match &report.udev_rule_file {
                    Some(file) => println!("  card reader access: {file}"),
                    None => println!("  card reader access: not installed"),
                }
                if !report.legacy_removed.is_empty() {
                    println!("  removed what the old shell helper left:");
                    for file in &report.legacy_removed {
                        println!("    {file}");
                    }
                }
                for warning in &report.warnings {
                    println!("  note: {warning}");
                }
                println!(
                    "Changes can now be written to a test card without a password: switch-sd-mgr delta-apply FILE"
                );
                println!("Check it any time with: switch-sd-mgr helper-status");
            }
            0
        }
        Err(error) => {
            let still_safe = "sudo is untouched: the new rule is only activated at the very end, after sudo's own check. Anything half installed is removed by `sudo switch-sd-mgr helper-uninstall`.";
            let what_to_do = if error.contains("administrator rights") {
                "Run the command shown above, from your own account, with sudo in front."
            } else {
                "Read the message above, fix what it names and run `sudo switch-sd-mgr helper-install` again."
            };
            print_plain_error(json, &error, still_safe, what_to_do);
            1
        }
    }
}

fn helper_uninstall_command(json: bool) -> i32 {
    use lib::platform::helper;
    if !cfg!(target_os = "linux") {
        println!("Nothing to remove: the card helper exists on Linux only.");
        return 0;
    }
    match helper::uninstall(&helper::Paths::system(), &helper::RealSystem, true) {
        Ok(report) => {
            if json {
                print_json(&serde_json::json!({"status": "ok", "result": report}));
            } else if report.removed.is_empty() {
                println!("Nothing to remove: the card helper was not installed.");
            } else {
                println!("Removed the card helper:");
                for file in &report.removed {
                    println!("  {file}");
                }
                for warning in &report.warnings {
                    println!("  note: {warning}");
                }
                println!(
                    "Writing a card now asks the operating system for administrator rights each time."
                );
            }
            0
        }
        Err(error) => {
            print_plain_error(
                json,
                &error,
                "Nothing was removed that was not listed; the sudo rule goes first, so a half removal never leaves a rule pointing at a missing program.",
                "Run `sudo switch-sd-mgr helper-uninstall` again.",
            );
            1
        }
    }
}

fn helper_protocol_command(json: bool) -> i32 {
    let ours = lib::platform::helperproto::HelperProtocol::ours();
    if json {
        print_json(&ours);
    } else {
        println!("card helper protocol: {}", ours.protocol);
        println!(
            "oldest program protocol served: {}",
            ours.oldest_client_protocol
        );
        println!("entry points: {}", ours.verbs.join(", "));
        println!("program version: {}", ours.program_version);
    }
    0
}

fn helper_status_command(json: bool) -> i32 {
    use lib::core::api::HelperProtocolState;
    let status = lib::core::api::helper_status();
    if json {
        print_json(&status);
        return 0;
    }
    println!("{}", status.note);
    println!("  card writing supported: {}", status.platform_supported);
    println!("  authorised by:          {:?}", status.method);
    if cfg!(target_os = "linux") {
        println!("  helper installed:       {}", status.helper_installed);
        if let Some(found) = status.helper_protocol {
            println!(
                "  helper protocol:        {found} (this program needs {} or newer)",
                status.protocol_needed
            );
        }
        match status.helper_state {
            HelperProtocolState::Current => println!("  helper is current:      true"),
            HelperProtocolState::NeedsReinstall => {
                println!("  helper is current:      false");
                if let Some(reason) = &status.reinstall_reason {
                    println!("  why:                    {reason}");
                }
            }
            HelperProtocolState::NotInstalled | HelperProtocolState::NotApplicable => {}
        }
        if let Some(ok) = status.passwordless {
            println!("  works without password: {ok}");
        }
        println!("  card reader access:     {}", status.udev_rule_installed);
        if matches!(
            status.helper_state,
            HelperProtocolState::NotInstalled | HelperProtocolState::NeedsReinstall
        ) {
            println!(
                "To set it up (or install it again), run once: {}",
                status.setup_command
            );
        }
    }
    0
}

fn image_copy_command(source: PathBuf, copy: PathBuf, json: bool) -> i32 {
    use lib::core::imagetools;
    let folder = match copy.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let free = imagetools::available_bytes(&folder);
    let show = !json && std::io::IsTerminal::is_terminal(&std::io::stderr());
    let mut last = 101;
    let mut progress = |done: u64, total: u64| {
        let percent = (done * 100 / total.max(1)) as i32;
        if show && percent != last {
            last = percent;
            eprint!("\rcopying {percent}%");
        }
    };
    let result = imagetools::copy_image_verified(&source, &copy, free, &mut progress);
    if show {
        eprintln!();
    }
    match result {
        Ok(report) => {
            if json {
                print_json(&report);
            } else {
                println!(
                    "COPY VERIFIED identical to the source ({} bytes, sha256 {})",
                    report.bytes, report.sha256
                );
            }
            0
        }
        Err(error) => {
            print_plain_error(
                json,
                &error,
                "The source was only read, and no copy was left behind.",
                "Fix what the message names (a new file name, free space, a readable source) and run it again.",
            );
            1
        }
    }
}

fn image_verify_command(image: PathBuf, card: String, json: bool) -> i32 {
    use lib::core::imagetools;
    let result = lib::platform::enumerate_disks()
        .map_err(|e| format!("cannot list the attached disks: {e}"))
        .and_then(|disks| imagetools::emummc_of_card(&disks, &card))
        .and_then(|(disk, start)| imagetools::compare_image_with_device(&image, &disk, start));
    match result {
        Ok(report) => {
            if json {
                print_json(&report);
            } else if report.identical {
                println!(
                    "VERIFIED: the card's emuMMC partition is identical to the image ({})",
                    report.image_sha256
                );
            } else {
                println!(
                    "MISMATCH: image {} but card {}",
                    report.image_sha256, report.device_sha256
                );
            }
            i32::from(!report.identical)
        }
        Err(error) => {
            let plain = lib::core::api::plain_from_message(&error);
            print_plain_error(json, &error, &plain.still_safe, &plain.what_to_do);
            1
        }
    }
}

/// The commands that need neither the workspace nor its configuration: the card-side commands, the
/// helper setup and the image tools. They work from any folder. Returns the exit code, or hands the
/// command back when it is not one of them.
#[allow(clippy::result_large_err)]
fn run_workspace_free(command: Commands, json: bool) -> Result<i32, Commands> {
    match command {
        Commands::DeltaApply {
            delta,
            card,
            undo_out,
            yes,
            dry_run,
            test_image,
            main_label,
        }
        | Commands::DeltaUndo {
            undo: delta,
            card,
            undo_out,
            yes,
            dry_run,
            test_image,
            main_label,
        } => Ok(delta_apply_command(
            delta,
            card,
            undo_out,
            yes,
            dry_run,
            test_image,
            &main_label,
            json,
        )),
        Commands::ElevatedApply {
            delta,
            card,
            main_label,
            undo_out,
            result_file,
            dry_run,
            confirmed,
            invoker_uid,
        } => Ok(elevated_apply_command(
            delta,
            card,
            main_label,
            undo_out,
            result_file,
            dry_run,
            confirmed,
            invoker_uid,
        )),
        Commands::DeviceHash {
            path,
            length,
            start,
            consistency,
        } => Ok(device_hash_command(path, length, start, consistency, json)),
        Commands::HelperInstall { user, no_udev_rule } => {
            Ok(helper_install_command(user, no_udev_rule, json))
        }
        Commands::HelperUninstall => Ok(helper_uninstall_command(json)),
        Commands::HelperStatus => Ok(helper_status_command(json)),
        Commands::HelperProtocol => Ok(helper_protocol_command(json)),
        Commands::ImageCopy { source, copy } => Ok(image_copy_command(source, copy, json)),
        Commands::ImageVerify { emummc_image, card } => {
            Ok(image_verify_command(emummc_image, card, json))
        }
        Commands::LabFilesCapture {
            card,
            dir,
            out,
            include_nintendo,
        } => Ok(labcli::files_capture(
            card,
            dir,
            out,
            include_nintendo,
            json,
        )),
        Commands::LabFilesDiff { before, after } => Ok(labcli::files_diff(before, after, json)),
        Commands::LabFakeCard { out, behind } => Ok(labcli::fake_card(out, behind, json)),
        Commands::LabFixtureOlder {
            card,
            dir,
            item,
            yes,
        } => Ok(labcli::fixture(
            labcli::Fixture::Older,
            card,
            dir,
            item,
            yes,
            json,
        )),
        Commands::LabFixtureModified {
            card,
            dir,
            item,
            yes,
        } => Ok(labcli::fixture(
            labcli::Fixture::Modified,
            card,
            dir,
            item,
            yes,
            json,
        )),
        Commands::LabFixtureClean { card, dir, yes } => Ok(labcli::fixture(
            labcli::Fixture::Clean,
            card,
            dir,
            None,
            yes,
            json,
        )),
        Commands::LabRun {
            scenario,
            target,
            dir,
            item,
            fake_sources,
            real,
            report,
            yes,
            verbose,
        } => Ok(labcli::run(
            labcli::RunArgs {
                scenario,
                target,
                dir,
                item,
                fake_sources,
                real,
                report,
                yes,
                verbose,
            },
            json,
        )),
        other => Err(other),
    }
}

/// Whether a command reads the workspace's configuration (sources, SD and RCM folders, settings).
/// Every other command works from any folder.
fn needs_workspace(command: &Commands) -> bool {
    matches!(
        command,
        Commands::Check { .. }
            | Commands::Update { .. }
            | Commands::Doctor
            | Commands::Plan { .. }
            | Commands::Preflight { .. }
            | Commands::List
            | Commands::Sync
            | Commands::Backup { .. }
            | Commands::Contents { .. }
            | Commands::Firmware { .. }
    )
}

/// The command tree with the one-line descriptions and examples of `clihelp` added.
fn command_with_help() -> clap::Command {
    use clap::CommandFactory;
    clihelp::decorate(Cli::command())
}

fn parse_cli() -> Cli {
    use clap::FromArgMatches;
    let matches = command_with_help().get_matches();
    Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit())
}

#[tokio::main]
async fn main() {
    let mut cli = parse_cli();
    let Some(command) = cli.command.take() else {
        // The app finds its own folders (beside the program when it is a portable package, else in the per-user
        // folder: core/userdata.rs), so an installed app needs no workspace next to it. Only a workspace the
        // person named has to exist.
        if cli.workspace.is_some()
            && let Err(error) = find_workspace(cli.workspace)
        {
            let plain = lib::core::api::plain_from_message(&error);
            print_plain_error(false, &error, &plain.still_safe, &plain.what_to_do);
            std::process::exit(2);
        }
        lib::run();
        return;
    };

    // These need no workspace: they work from anywhere.
    match &command {
        Commands::Games { args } => std::process::exit(gamescli::run(args, cli.json)),
        Commands::SelfUpdate { check, yes } => {
            std::process::exit(gamescli::self_update(*check, *yes, cli.json))
        }
        Commands::ClonePlan { args } => {
            let mut words = vec!["clone-plan".to_string()];
            words.extend(args.iter().cloned());
            std::process::exit(gamescli::run(&words, cli.json))
        }
        _ => {}
    }
    let mut command = match run_workspace_free(command, cli.json) {
        Ok(code) => std::process::exit(code),
        Err(command) => command,
    };

    if let Err(error) = resolve_card_images(&mut command) {
        print_summary(cli.json, "error", &error);
        std::process::exit(2);
    }

    let workspace = match find_workspace(cli.workspace) {
        Ok(path) => path,
        // A command that reads no configuration works from any folder.
        Err(_) if !needs_workspace(&command) => {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        }
        Err(error) => {
            print_summary(cli.json, "error", &error);
            std::process::exit(2);
        }
    };
    let state = match build_state(workspace, cli.sd.clone(), cli.rcm.clone()) {
        Ok(state) => state,
        Err(error) => {
            print_summary(cli.json, "error", &error);
            std::process::exit(1);
        }
    };
    let mut exit_code = 0;

    match command {
        Commands::Check { id } => match match id.as_deref() {
            Some(source_id) => lib::check_updates_logic_for_source(&state, source_id).await,
            None => lib::check_updates_logic(&state).await,
        } {
            Ok(results) => {
                let filtered = results;
                if id.is_some() && filtered.is_empty() {
                    print_summary(cli.json, "error", "Requested source ID was not found");
                    exit_code = 2;
                } else if cli.json {
                    print_json(&filtered);
                } else {
                    for result in &filtered {
                        println!(
                            "[{}] {}: {} -> {}",
                            if result["has_update"].as_bool().unwrap_or(false) {
                                "UPDATE"
                            } else {
                                result["status"].as_str().unwrap_or("UNKNOWN")
                            },
                            result["name"].as_str().unwrap_or("Unknown"),
                            result["local_version"].as_str().unwrap_or("None"),
                            result["remote_version"].as_str().unwrap_or("None")
                        );
                    }
                }
                if filtered.iter().any(|result| result["status"] == "error") {
                    exit_code = 1;
                }
            }
            Err(error) => {
                print_summary(cli.json, "error", &error);
                exit_code = if error.starts_with("Requested source ID was not found") {
                    2
                } else {
                    1
                };
            }
        },
        Commands::Update { ids, all } => {
            let target_ids = if all {
                match lib::check_updates_logic(&state).await {
                    Ok(results) => results
                        .iter()
                        .filter(|result| {
                            matches!(
                                result["status"].as_str(),
                                Some("update_available" | "not_installed")
                            )
                        })
                        .filter_map(|result| result["id"].as_str().map(str::to_owned))
                        .collect(),
                    Err(error) => {
                        print_summary(cli.json, "error", &error);
                        exit_code = 1;
                        Vec::new()
                    }
                }
            } else {
                ids
            };
            if target_ids.is_empty() {
                print_summary(
                    cli.json,
                    "error",
                    "No source IDs supplied and no installable updates found",
                );
                exit_code = 2;
            } else if exit_code == 0 {
                match lib::run_update_logic(&state, target_ids).await {
                    Ok(message) => print_summary(cli.json, "success", &message),
                    Err(error) => {
                        print_summary(cli.json, "error", &error);
                        exit_code = 1;
                    }
                }
            }
        }
        Commands::Doctor => {
            let (workspace, data_root, sd_root, rcm_root, custom_root, manifest_path, sources_path) = {
                let config_mgr = state.config_mgr.lock().unwrap();
                let app_config = state.app_config.lock().unwrap();
                let manifest_path = config_mgr.resolve_data_file(
                    app_config.paths.get("manifest_lock").map(String::as_str),
                    "manifest.lock",
                );
                let sources_path = config_mgr.resolve_data_file(
                    app_config.paths.get("sources_json").map(String::as_str),
                    "sources.json",
                );
                (
                    config_mgr.workspace_root.clone(),
                    config_mgr.data_root.clone(),
                    config_mgr.sd_root.clone(),
                    config_mgr.rcm_root.clone(),
                    config_mgr.custom_dir.clone(),
                    manifest_path,
                    sources_path,
                )
            };
            let mut failures = Vec::new();
            for (label, path) in [
                ("workspace", workspace.clone()),
                ("configs", data_root.clone()),
                ("SD", sd_root.clone()),
                ("RCMLoader", rcm_root.clone()),
                ("Custom_stuff", custom_root.clone()),
            ] {
                if !path.is_dir() {
                    failures.push(format!("{label} directory is missing: {}", path.display()));
                }
            }
            let config_path = data_root.join("config.json");
            if !config_path.is_file() {
                failures.push(format!(
                    "Configuration file is missing: {}",
                    config_path.display()
                ));
            }
            if !sources_path.is_file() {
                failures.push(format!(
                    "Sources file is missing: {}",
                    sources_path.display()
                ));
            }
            if config_path.is_file() {
                match std::fs::read_to_string(&config_path)
                    .map_err(|error| error.to_string())
                    .and_then(|content| {
                        serde_json::from_str::<lib::core::config::AppConfig>(&content)
                            .map_err(|error| error.to_string())
                    }) {
                    Ok(_) => {}
                    Err(error) => failures.push(format!(
                        "Configuration file is invalid ({}): {error}",
                        config_path.display()
                    )),
                }
            }
            if sources_path.is_file() {
                match std::fs::read_to_string(&sources_path)
                    .map_err(|error| error.to_string())
                    .and_then(|content| {
                        serde_json::from_str::<Vec<lib::core::downloader::Source>>(&content)
                            .map_err(|error| error.to_string())
                    })
                    .and_then(|sources| lib::core::downloader::validate_sources(&sources))
                {
                    Ok(()) => {}
                    Err(error) => failures.push(format!(
                        "Sources file is invalid ({}): {error}",
                        sources_path.display()
                    )),
                }
            }
            match lib::core::manifest::ManifestManager::new(manifest_path.clone()) {
                Ok(manifest) => {
                    if manifest.data.entries.is_empty() {
                        // An empty manifest is the expected state for a fresh portable bundle.
                    }
                }
                Err(error) => failures.push(error.to_string()),
            }
            let status = if failures.is_empty() { "ok" } else { "error" };
            if cli.json {
                print_json(&serde_json::json!({
                    "status": status,
                    "workspace": workspace,
                    "paths": {
                        "configs": data_root,
                        "sd": sd_root,
                        "rcmloader": rcm_root,
                        "custom_stuff": custom_root,
                    },
                    "failures": failures,
                }));
            } else if failures.is_empty() {
                println!(
                    "[ok] Portable workspace initialized: {}",
                    workspace.display()
                );
            } else {
                print_summary(cli.json, "error", &failures.join("; "));
            }
            if !failures.is_empty() {
                exit_code = 1;
            }
        }
        Commands::Backup { action } => match action {
            BackupAction::Create {
                out,
                include_games,
                max_file_gib,
                force,
                dry_run,
            } => {
                use lib::core::preflight::VolumeProbe;
                let sd_root = state.config_mgr.lock().unwrap().sd_root.clone();
                let options = lib::core::sdbackup::BackupOptions {
                    max_file_bytes: max_file_gib.saturating_mul(1024 * 1024 * 1024),
                    include_games,
                };
                let result = (|| -> Result<(serde_json::Value, bool), String> {
                    let plan = lib::core::sdbackup::plan_backup(&sd_root, &options)
                        .map_err(|e| e.to_string())?;
                    let destination = out.unwrap_or_else(|| {
                        lib::core::sdbackup::default_backup_root()
                            .join(lib::core::clock::stamp_local_now())
                    });
                    let mut probe_path = destination.clone();
                    while !probe_path.exists() && probe_path.pop() {}
                    let free = lib::core::preflight::SystemProbe
                        .probe(&probe_path)
                        .free_bytes;
                    let fits = lib::core::sdbackup::check_destination(
                        &sd_root,
                        &destination,
                        &plan,
                        free,
                        force,
                    );
                    if dry_run {
                        let problem = fits.as_ref().err().map(|e| e.to_string());
                        return Ok((
                            serde_json::json!({
                                "dry_run": true,
                                "source": plan.source,
                                "destination": destination,
                                "files": plan.files.len(),
                                "bytes": plan.total_bytes,
                                "free_bytes": free,
                                "fits": problem.is_none(),
                                "problem": problem,
                                "skipped": plan.skipped,
                                "skipped_bytes": plan.skipped_bytes,
                            }),
                            true,
                        ));
                    }
                    fits.map_err(|e| e.to_string())?;
                    let report = lib::core::sdbackup::run_backup(&sd_root, &destination, &plan)
                        .map_err(|e| e.to_string())?;
                    let ok = report.verified;
                    Ok((serde_json::to_value(report).map_err(|e| e.to_string())?, ok))
                })();
                match result {
                    Ok((value, ok)) => {
                        if cli.json {
                            print_json(&value);
                        } else {
                            println!(
                                "{}: {} file(s), {} bytes{}",
                                value["destination"].as_str().unwrap_or("backup"),
                                value["files"],
                                value["bytes"],
                                if value["dry_run"].as_bool() == Some(true) {
                                    " (dry run, nothing written)"
                                } else if ok {
                                    ", checksums verified"
                                } else {
                                    ", VERIFICATION FAILED"
                                }
                            );
                            if let Some(problem) = value["problem"].as_str() {
                                println!("Problem: {problem}");
                            }
                            for item in value["skipped"].as_array().into_iter().flatten() {
                                println!(
                                    "  skipped {} ({} bytes): {}",
                                    item["path"].as_str().unwrap_or("?"),
                                    item["bytes"],
                                    item["reason"].as_str().unwrap_or("")
                                );
                            }
                        }
                        if !ok || value["fits"].as_bool() == Some(false) {
                            exit_code = 1;
                        }
                    }
                    Err(error) => {
                        print_summary(cli.json, "error", &error);
                        exit_code = 1;
                    }
                }
            }
            BackupAction::Verify { dir } => match lib::core::sdbackup::verify_backup(&dir) {
                Ok(report) => {
                    if cli.json {
                        print_json(&report);
                    } else {
                        println!(
                            "{} file(s) checked: {} mismatched, {} missing, {} unlisted",
                            report.checked,
                            report.mismatches.len(),
                            report.missing.len(),
                            report.extra.len()
                        );
                    }
                    if !report.is_clean() {
                        exit_code = 1;
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error.to_string());
                    exit_code = 1;
                }
            },
        },
        Commands::Contents { action } => {
            match run_contents_action(&state, action, cli.json).await {
                Ok(code) => exit_code = code,
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::Firmware { action } => {
            let result = run_firmware_action(&state, action, cli.json).await;
            match result {
                Ok(code) => exit_code = code,
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::FirmwareDb {
            dir,
            keys,
            compare_save,
        } => {
            let result = (|| -> Result<serde_json::Value, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let generated = lib::core::ncmdb::generate_from_folder(&dir, &keys)
                    .map_err(|e| e.to_string())?;
                let mut report = serde_json::json!({ "generated_entries": generated.len() });
                if let Some(save) = compare_save {
                    let bytes = std::fs::read(&save).map_err(|e| e.to_string())?;
                    let at = bytes
                        .windows(4)
                        .position(|w| w == b"IMKV")
                        .ok_or("no IMKV block in the save")?;
                    let real =
                        lib::core::ncmdb::parse_imkv(&bytes[at..]).map_err(|e| e.to_string())?;
                    let (mut same, mut different, mut missing) = (0, Vec::new(), Vec::new());
                    for (key, value) in &real {
                        match generated.get(key) {
                            Some(mine) if mine == value => same += 1,
                            Some(mine) => different.push(format!(
                                "{} real {}B generated {}B",
                                hex::encode(&key[..8]),
                                value.len(),
                                mine.len()
                            )),
                            None => missing.push(hex::encode(&key[..12])),
                        }
                    }
                    let extra = generated
                        .keys()
                        .filter(|key| !real.iter().any(|(k, _)| k == *key))
                        .count();
                    let mut ordered: Vec<(Vec<u8>, Vec<u8>)> =
                        generated.clone().into_iter().collect();
                    ordered.sort_by_key(|(key, _)| {
                        (
                            u64::from_le_bytes(key[..8].try_into().unwrap_or_default()),
                            u32::from_le_bytes(key[8..12].try_into().unwrap_or_default()),
                        )
                    });
                    let rebuilt = {
                        let mut out = b"IMKV\0\0\0\0".to_vec();
                        out.extend_from_slice(&(ordered.len() as u32).to_le_bytes());
                        for (key, value) in &ordered {
                            out.extend_from_slice(b"IMEN");
                            out.extend_from_slice(&(key.len() as u32).to_le_bytes());
                            out.extend_from_slice(&(value.len() as u32).to_le_bytes());
                            out.extend_from_slice(key);
                            out.extend_from_slice(value);
                        }
                        out
                    };
                    let real_len = real
                        .iter()
                        .map(|(k, v)| 12 + k.len() + v.len())
                        .sum::<usize>()
                        + 12;
                    report["real_entries"] = serde_json::json!(real.len());
                    report["identical"] = serde_json::json!(same);
                    report["different"] = serde_json::json!(different);
                    report["missing_from_generated"] = serde_json::json!(missing);
                    report["extra_in_generated"] = serde_json::json!(extra);
                    report["rebuilt_block_identical_to_real_block"] = serde_json::json!(
                        bytes[at..].starts_with(&rebuilt) && rebuilt.len() == real_len
                    );
                }
                Ok(report)
            })();
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NcaRomfs { nca, keys, out } => {
            let result = (|| -> Result<Vec<String>, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let mut file = std::fs::File::open(&nca).map_err(|e| e.to_string())?;
                let files = lib::core::nand::extract_romfs(&mut file, &keys, 256 * 1024 * 1024)
                    .map_err(|e| e.to_string())?;
                let mut lines = Vec::new();
                for (path, data) in &files {
                    if let Some(out) = &out {
                        let target = out.join(path);
                        if let Some(parent) = target.parent() {
                            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                        }
                        std::fs::write(&target, data).map_err(|e| e.to_string())?;
                    }
                    lines.push(format!("{path} ({} bytes)", data.len()));
                }
                Ok(lines)
            })();
            match result {
                Ok(lines) => lines.iter().for_each(|line| println!("{line}")),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NandPartition {
            image,
            keys,
            base_offset,
            name,
            bis_key,
            out,
        } => {
            let result = (|| -> Result<usize, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let source =
                    lib::core::nand::SplitImage::open(&image).map_err(|e| e.to_string())?;
                let data = lib::core::nand::read_partition_decrypted(
                    source,
                    base_offset,
                    &keys,
                    &name,
                    &bis_key,
                )
                .map_err(|e| e.to_string())?;
                std::fs::write(&out, &data).map_err(|e| e.to_string())?;
                Ok(data.len())
            })();
            match result {
                Ok(len) => println!("{name} -> {} ({len} bytes)", out.display()),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::FirmwareBoot {
            dir,
            keys,
            image,
            base_offset,
            hardware,
        } => {
            let result = (|| -> Result<serde_json::Value, String> {
                use lib::core::bootimages::{Hardware, check_partition, package2_from_folder};
                let hardware = match hardware.as_str() {
                    "mariko" => Hardware::Mariko,
                    "erista" => Hardware::Erista,
                    other => return Err(format!("unknown hardware {other}")),
                };
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let (normal, safe) = hardware.title_ids();
                let normal =
                    package2_from_folder(&dir, &keys, normal).map_err(|e| e.to_string())?;
                let safe = package2_from_folder(&dir, &keys, safe).map_err(|e| e.to_string())?;
                let mut checks = Vec::new();
                for (name, package) in [
                    ("BCPKG2-1-Normal-Main", &normal),
                    ("BCPKG2-2-Normal-Sub", &normal),
                    ("BCPKG2-3-SafeMode-Main", &safe),
                    ("BCPKG2-4-SafeMode-Sub", &safe),
                ] {
                    let source =
                        lib::core::nand::SplitImage::open(&image).map_err(|e| e.to_string())?;
                    let data = lib::core::nand::read_partition_raw(source, base_offset, name)
                        .map_err(|e| e.to_string())?;
                    checks.push(check_partition(name, &data, package));
                }
                Ok(serde_json::json!({
                    "hardware": hardware,
                    "normal_package2_bytes": normal.len(),
                    "safe_package2_bytes": safe.len(),
                    "partitions": checks,
                }))
            })();
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::SaveRead { save, path, out } => {
            let result = (|| -> Result<usize, String> {
                if out.exists() {
                    return Err(format!("{} already exists", out.display()));
                }
                let container = lib::core::savefs::SaveContainer::parse(
                    std::fs::read(&save).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let data = container.read_file(&path).map_err(|e| e.to_string())?;
                std::fs::write(&out, &data).map_err(|e| e.to_string())?;
                Ok(data.len())
            })();
            match result {
                Ok(len) => println!("{path} -> {} ({len} bytes)", out.display()),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::SaveLs { save } => {
            let result = (|| -> Result<serde_json::Value, String> {
                let container = lib::core::savefs::SaveContainer::parse(
                    std::fs::read(&save).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let files = container.list_files().map_err(|e| e.to_string())?;
                Ok(serde_json::json!(
                    files
                        .iter()
                        .map(|(path, length)| serde_json::json!({ "path": path, "length": length }))
                        .collect::<Vec<_>>()
                ))
            })();
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::SaveDiff { before, after } => {
            let result = (|| -> Result<serde_json::Value, String> {
                let load = |path: &PathBuf| -> Result<lib::core::savefs::SaveContainer, String> {
                    lib::core::savefs::SaveContainer::parse(
                        std::fs::read(path).map_err(|e| e.to_string())?,
                    )
                    .map_err(|e| e.to_string())
                };
                let (old, new) = (load(&before)?, load(&after)?);
                let old_files: std::collections::BTreeMap<String, u64> = old
                    .list_files()
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .collect();
                let new_files: std::collections::BTreeMap<String, u64> = new
                    .list_files()
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .collect();
                let mut added = Vec::new();
                let mut removed = Vec::new();
                let mut changed = Vec::new();
                for (path, length) in &new_files {
                    match old_files.get(path) {
                        None => added.push(serde_json::json!({ "path": path, "length": length })),
                        Some(old_length) => {
                            let a = old.read_file(path).map_err(|e| e.to_string())?;
                            let b = new.read_file(path).map_err(|e| e.to_string())?;
                            if a == b {
                                continue;
                            }
                            let mut ranges: Vec<(usize, usize)> = Vec::new();
                            let mut total = 0usize;
                            if a.len() == b.len() {
                                let mut start: Option<usize> = None;
                                for i in 0..=a.len() {
                                    let differs = i < a.len() && a[i] != b[i];
                                    match (differs, start) {
                                        (true, None) => start = Some(i),
                                        (false, Some(s)) => {
                                            // Merge ranges separated by fewer than 16 equal bytes.
                                            match ranges.last_mut() {
                                                Some(last) if s - last.1 < 16 => last.1 = i,
                                                _ => ranges.push((s, i)),
                                            }
                                            start = None;
                                        }
                                        _ => {}
                                    }
                                    if differs {
                                        total += 1;
                                    }
                                }
                            }
                            changed.push(serde_json::json!({
                                "path": path, "length_before": old_length, "length_after": length,
                                "differing_bytes": total, "ranges": ranges.len(),
                                "first_ranges": ranges.iter().take(12).map(|(s, e)| format!("{s:#x}+{}", e - s)).collect::<Vec<_>>(),
                            }));
                        }
                    }
                }
                for (path, length) in &old_files {
                    if !new_files.contains_key(path) {
                        removed.push(serde_json::json!({ "path": path, "length": length }));
                    }
                }
                Ok(serde_json::json!({ "added": added, "removed": removed, "changed": changed }))
            })();
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::SaveVerify { save, keys } => {
            let result = (|| -> Result<serde_json::Value, String> {
                let mac = match keys {
                    Some(path) => Some(save_mac_key(&path)?),
                    None => None,
                };
                let bytes = std::fs::read(&save).map_err(|e| e.to_string())?;
                let container =
                    lib::core::savefs::SaveContainer::parse(bytes).map_err(|e| e.to_string())?;
                let report = container.verify(mac.as_ref()).map_err(|e| e.to_string())?;
                Ok(serde_json::json!({ "ok": report.all_ok(), "report": report }))
            })();
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::SaveEdit {
            save,
            keys,
            out,
            delete,
            rmdir,
            mkdir,
            set,
            patch,
            timestamp,
        } => {
            let result = (|| -> Result<String, String> {
                use lib::core::savefs::EditOp;
                if out == save {
                    return Err("--out must differ from --save; the input is never modified".into());
                }
                if out.exists() {
                    return Err(format!("{} already exists", out.display()));
                }
                let mac = save_mac_key(&keys)?;
                let container = lib::core::savefs::SaveContainer::parse(
                    std::fs::read(&save).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let mut ops = Vec::new();
                ops.extend(delete.into_iter().map(EditOp::Delete));
                ops.extend(rmdir.into_iter().map(EditOp::Rmdir));
                ops.extend(mkdir.into_iter().map(EditOp::Mkdir));
                for item in set {
                    let (path, file) = item
                        .split_once('=')
                        .ok_or_else(|| format!("--set {item}: expected PATH=FILE"))?;
                    ops.push(EditOp::Set {
                        path: path.to_string(),
                        data: std::fs::read(file).map_err(|e| format!("{file}: {e}"))?,
                    });
                }
                for item in patch {
                    let (target, hex) = item
                        .split_once('=')
                        .ok_or_else(|| format!("--patch {item}: expected PATH@OFFSET=HEXBYTES"))?;
                    let (path, offset) = target
                        .rsplit_once('@')
                        .ok_or_else(|| format!("--patch {item}: expected PATH@OFFSET=HEXBYTES"))?;
                    let offset = match offset.strip_prefix("0x") {
                        Some(h) => u64::from_str_radix(h, 16),
                        None => offset.parse(),
                    }
                    .map_err(|e| format!("--patch {item}: bad offset: {e}"))?;
                    ops.push(EditOp::Patch {
                        path: path.to_string(),
                        offset,
                        bytes: hex::decode(hex).map_err(|e| format!("--patch {item}: {e}"))?,
                    });
                }
                if ops.is_empty() {
                    return Err(
                        "nothing to do: give --delete, --set, --patch, --mkdir or --rmdir".into(),
                    );
                }
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_secs() as u32;
                let updated =
                    lib::core::savefs::apply_ops(&container, &ops, &mac, timestamp.unwrap_or(now))
                        .map_err(|e| e.to_string())?;
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                std::io::Write::write_all(
                    &mut options.open(&out).map_err(|e| e.to_string())?,
                    &updated,
                )
                .map_err(|e| e.to_string())?;
                Ok(format!(
                    "wrote {} ({} bytes, {} operation(s), verified)",
                    out.display(),
                    updated.len(),
                    ops.len()
                ))
            })();
            match result {
                Ok(line) => println!("{line}"),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::SaveReplace {
            save,
            path,
            data,
            keys,
            out,
            timestamp,
        } => {
            let result = (|| -> Result<String, String> {
                if out == save {
                    return Err("--out must differ from --save; the input is never modified".into());
                }
                if out.exists() {
                    return Err(format!("{} already exists", out.display()));
                }
                let mac = save_mac_key(&keys)?;
                let container = lib::core::savefs::SaveContainer::parse(
                    std::fs::read(&save).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let content = std::fs::read(&data).map_err(|e| e.to_string())?;
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_secs() as u32;
                let updated = container
                    .replace_file(&path, &content, &mac, timestamp.unwrap_or(now))
                    .map_err(|e| e.to_string())?;
                // The result must verify before it is written anywhere.
                let check = lib::core::savefs::SaveContainer::parse(updated.clone())
                    .and_then(|c| c.verify(Some(&mac)))
                    .map_err(|e| e.to_string())?;
                if !check.all_ok() {
                    return Err(
                        "the rebuilt save failed its own verification; nothing written".into(),
                    );
                }
                std::fs::write(&out, &updated).map_err(|e| e.to_string())?;
                Ok(format!(
                    "wrote {} ({} bytes, verified)",
                    out.display(),
                    updated.len()
                ))
            })();
            match result {
                Ok(line) => println!("{line}"),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::RepairContentFolders {
            image,
            keys,
            base_offset,
            delta_out,
        } => {
            let result = (|| -> anyhow::Result<serde_json::Value> {
                use lib::core::{cardhealth, installer as inst, nand};
                let keys = nand::Keys::load(&keys)?;
                let mode = DeltaMode {
                    delta_out: Some(delta_out.clone()),
                    ..Default::default()
                };
                let shared = open_delta_overlay(&image, base_offset, &mode)?;
                let overlaid = inst::Image::overlaid(&image, base_offset, &keys, &shared);
                let rewritten = cardhealth::repair_content_folders(&overlaid)?;
                let mut value = finish_delta(
                    &shared,
                    &image,
                    base_offset,
                    &mode,
                    "repair content folders".into(),
                )?;
                value["folders_rewritten"] = serde_json::json!(rewritten);
                Ok(value)
            })();
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &error.to_string());
                    exit_code = 1;
                }
            }
        }
        Commands::FatDump {
            image,
            keys,
            base_offset,
            path,
            partition,
        } => {
            if std::env::var("FAT_DUMP_HEX").is_ok() {
                let r = (|| -> Result<Vec<String>, String> {
                    let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                    let file = lib::core::nand::SplitImage::from_store(
                        lib::core::nandstore::open_single_or_set(&image)
                            .map_err(|e| e.to_string())?,
                    );
                    let mut volume =
                        lib::core::nand::open_partition_rw(file, base_offset, &keys, &partition)
                            .map_err(|e| e.to_string())?;
                    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
                    lib::core::fatraw::dump_directory_hex(&mut volume, &parts)
                        .map_err(|e| e.to_string())
                })();
                match r {
                    Ok(lines) => lines.iter().for_each(|l| println!("{l}")),
                    Err(e) => eprintln!("{e}"),
                }
                std::process::exit(0);
            }
            let result = (|| -> Result<Vec<lib::core::fatraw::RawEntry>, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let file = lib::core::nand::SplitImage::from_store(
                    lib::core::nandstore::open_single_or_set(&image).map_err(|e| e.to_string())?,
                );
                let mut volume =
                    lib::core::nand::open_partition_rw(file, base_offset, &keys, &partition)
                        .map_err(|e| e.to_string())?;
                let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
                lib::core::fatraw::dump_directory(&mut volume, &parts).map_err(|e| e.to_string())
            })();
            match result {
                Ok(entries) => {
                    if cli.json {
                        print_json(&entries);
                    } else {
                        for e in &entries {
                            println!(
                                "{:#04x} {:<11} lfn={} case={:#04x} cl={} size={} c={} a={} m={}  {}",
                                e.attributes,
                                e.short_name,
                                e.lfn_entries,
                                e.case_flags,
                                e.first_cluster,
                                e.size,
                                e.created,
                                e.accessed,
                                e.modified,
                                e.name
                            );
                        }
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NandLs {
            image,
            keys,
            base_offset,
            path,
            partition,
            limit,
        } => {
            let result = (|| -> Result<Vec<(String, u8)>, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                // Opened read-only: the encrypted view is only ever read here.
                let file = lib::core::nand::SplitImage::from_store(
                    lib::core::nandstore::open_single_or_set(&image).map_err(|e| e.to_string())?,
                );
                let mut volume =
                    lib::core::nand::open_partition_rw(file, base_offset, &keys, &partition)
                        .map_err(|e| e.to_string())?;
                let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
                lib::core::fatraw::list_attributes(&mut volume, &parts).map_err(|e| e.to_string())
            })();
            match result {
                Ok(entries) => {
                    let mut counts = std::collections::BTreeMap::new();
                    for (_, attribute) in &entries {
                        *counts.entry(*attribute).or_insert(0usize) += 1;
                    }
                    println!(
                        "{} entries; attribute byte counts: {:?}",
                        entries.len(),
                        counts
                    );
                    for (name, attribute) in entries.iter().take(limit) {
                        println!("  {attribute:#04x}  {name}");
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::FirmwareInstall {
            image,
            dir,
            keys,
            base_offset,
            hardware,
            apply,
            yes,
            boot_only,
        } => {
            let result = (|| -> Result<serde_json::Value, String> {
                use lib::core::bootimages::Hardware;
                let hardware = match hardware.as_str() {
                    "mariko" => Hardware::Mariko,
                    "erista" => Hardware::Erista,
                    other => return Err(format!("unknown hardware {other}")),
                };
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let analysis =
                    lib::core::fwinstall::analyze_image(&image, base_offset, &dir, &keys, hardware)
                        .map_err(|e| e.to_string())?;
                let mut out = serde_json::json!({ "plan": analysis.report() });
                if apply {
                    if !yes {
                        return Err("--apply needs --yes".into());
                    }
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|e| e.to_string())?
                        .as_secs() as u32;
                    if boot_only {
                        let copies = lib::core::fwinstall::apply_boot_images_only(
                            &image,
                            base_offset,
                            &analysis,
                        )
                        .map_err(|e| e.to_string())?;
                        out["applied"] = serde_json::json!({ "package1_copies_written": copies });
                        return Ok(out);
                    }
                    let report =
                        lib::core::fwinstall::apply(&image, base_offset, &keys, &analysis, now)
                            .map_err(|e| e.to_string())?;
                    out["applied"] = serde_json::json!(report);
                }
                Ok(out)
            })();
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NcaDecrypt { nca, keys, out } => {
            let result = (|| -> Result<Vec<lib::core::nand::NcaSectionInfo>, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let mut file = std::fs::File::open(&nca).map_err(|e| e.to_string())?;
                let sections =
                    lib::core::nand::decrypt_nca_sections(&mut file, &keys, 256 * 1024 * 1024)
                        .map_err(|e| e.to_string())?;
                std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                let mut infos = Vec::new();
                for (info, data) in sections {
                    std::fs::write(out.join(format!("section{}.bin", info.index)), data)
                        .map_err(|e| e.to_string())?;
                    infos.push(info);
                }
                Ok(infos)
            })();
            match result {
                Ok(infos) => print_json(&infos),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NcaScan { dir, keys } => {
            let result = (|| -> Result<Vec<serde_json::Value>, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let mut rows = Vec::new();
                for sub in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
                    let sub = sub.map_err(|e| e.to_string())?.path();
                    if !sub.is_dir() {
                        continue;
                    }
                    for entry in std::fs::read_dir(&sub).map_err(|e| e.to_string())? {
                        let path = entry.map_err(|e| e.to_string())?.path();
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or_default()
                            .to_string();
                        if !name.ends_with(".nca") {
                            continue;
                        }
                        let (first, size) = if path.is_dir() {
                            let mut parts: Vec<_> = std::fs::read_dir(&path)
                                .map_err(|e| e.to_string())?
                                .filter_map(|e| e.ok().map(|e| e.path()))
                                .collect();
                            parts.sort();
                            let size: u64 = parts
                                .iter()
                                .filter_map(|p| p.metadata().ok())
                                .map(|m| m.len())
                                .sum();
                            match parts.first() {
                                Some(first) => (first.clone(), size),
                                None => continue,
                            }
                        } else {
                            let size = path.metadata().map(|m| m.len()).unwrap_or(0);
                            (path.clone(), size)
                        };
                        let brief = std::fs::File::open(&first)
                            .map_err(|e| e.to_string())
                            .and_then(|mut f| {
                                lib::core::nand::nca_brief(&mut f, &keys).map_err(|e| e.to_string())
                            });
                        rows.push(match brief {
                            Ok((program_id, content_type)) => serde_json::json!({
                                "path": path, "id": name.trim_end_matches(".nca"), "size": size,
                                "program_id": format!("{program_id:016x}"), "content_type": content_type,
                            }),
                            Err(error) => serde_json::json!({ "path": path, "id": name, "size": size, "error": error }),
                        });
                    }
                }
                Ok(rows)
            })();
            match result {
                Ok(rows) => print_json(&rows),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NandFileMap {
            image,
            keys,
            base_offset,
            partition,
            out,
        } => {
            let result = (|| -> Result<usize, String> {
                if out.exists() {
                    return Err(format!("{} already exists", out.display()));
                }
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let source =
                    lib::core::nand::SplitImage::open(&image).map_err(|e| e.to_string())?;
                let map =
                    lib::core::nand::partition_file_map(source, base_offset, &keys, &partition)
                        .map_err(|e| e.to_string())?;
                std::fs::write(&out, serde_json::to_vec(&map).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                Ok(map.len())
            })();
            match result {
                Ok(count) => println!("{partition}: {count} files -> {}", out.display()),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NandSnapshot {
            image,
            keys,
            base_offset,
            out,
        } => {
            let result = (|| -> Result<Vec<(String, usize)>, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let source =
                    lib::core::nand::SplitImage::open(&image).map_err(|e| e.to_string())?;
                lib::core::nand::write_snapshot(source, base_offset, &keys, &out)
                    .map_err(|e| e.to_string())
            })();
            match result {
                Ok(counts) => {
                    for (name, count) in counts {
                        println!("{name}: {count} files");
                    }
                    println!("snapshot -> {}", out.display());
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::PackageVerify { file, keys } => {
            let result =
                (|| -> Result<(lib::core::ncz::PackageVerification, Vec<String>), String> {
                    let keys = match keys {
                        Some(path) => {
                            Some(lib::core::nand::Keys::load(&path).map_err(|e| e.to_string())?)
                        }
                        None => None,
                    };
                    let json = cli.json;
                    let verification = lib::core::ncz::verify_package(&file, |check| {
                        if !json {
                            println!(
                                "{:<4} {} {:>12} bytes{}{}",
                                if check.ok { "ok" } else { "BAD" },
                                check.name,
                                check.bytes,
                                if check.compressed { "  (ncz)" } else { "" },
                                check
                                    .error
                                    .as_ref()
                                    .map(|e| format!("  error: {e}"))
                                    .unwrap_or_default()
                            );
                        }
                    })
                    .map_err(|e| format!("{e:#}"))?;
                    let mismatches = match keys.as_ref() {
                        Some(keys) => {
                            let report = lib::core::nspfile::inspect(&file, Some(keys), false)
                                .map_err(|e| format!("{e:#}"))?;
                            lib::core::ncz::cross_check(&report, &verification)
                        }
                        None => Vec::new(),
                    };
                    Ok((verification, mismatches))
                })();
            match result {
                Ok((verification, mismatches)) => {
                    if cli.json {
                        print_json(&serde_json::json!({
                            "verification": verification,
                            "meta_mismatches": mismatches,
                            "megabytes_per_second": verification.megabytes_per_second(),
                            "all_ok": verification.all_ok() && mismatches.is_empty(),
                        }));
                    } else {
                        for problem in &verification.problems {
                            println!("problem: {problem}");
                        }
                        for mismatch in &mismatches {
                            println!("meta mismatch: {mismatch}");
                        }
                        println!(
                            "{} NCA(s) checked, {} skipped, {:.1} MB in {:.1} s ({:.1} MB/s): {}",
                            verification.checks.len(),
                            verification.skipped.len(),
                            verification.verified_bytes as f64 / 1e6,
                            verification.seconds,
                            verification.megabytes_per_second(),
                            if verification.all_ok() && mismatches.is_empty() {
                                "ALL VERIFIED"
                            } else {
                                "NOT VERIFIED"
                            }
                        );
                    }
                    if !(verification.all_ok() && mismatches.is_empty()) {
                        exit_code = 1;
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NspInspect {
            file,
            keys,
            deep,
            verify_content,
        } => {
            let result = (|| -> Result<lib::core::nspfile::PackageReport, String> {
                let keys = match keys {
                    Some(path) => {
                        Some(lib::core::nand::Keys::load(&path).map_err(|e| e.to_string())?)
                    }
                    None => None,
                };
                lib::core::nspfile::inspect(&file, keys.as_ref(), deep)
                    .map_err(|e| format!("{e:#}"))
            })();
            match result {
                Ok(report) => {
                    let verification = if verify_content {
                        match lib::core::ncz::verify_package(&file, |_| {}) {
                            Ok(v) => Some(v),
                            Err(error) => {
                                print_summary(cli.json, "error", &format!("{error:#}"));
                                exit_code = 1;
                                None
                            }
                        }
                    } else {
                        None
                    };
                    if cli.json {
                        match &verification {
                            Some(v) => print_json(&serde_json::json!({
                                "package": report,
                                "verification": v,
                            })),
                            None => print_json(&report),
                        }
                    } else {
                        print_package_report(&report);
                        if let Some(v) = &verification {
                            for check in &v.checks {
                                println!(
                                    "{:<4} {} ({} bytes)",
                                    if check.ok { "ok" } else { "BAD" },
                                    check.name,
                                    check.bytes
                                );
                            }
                            println!(
                                "content check: {} NCA(s), {:.1} MB/s: {}",
                                v.checks.len(),
                                v.megabytes_per_second(),
                                if v.all_ok() {
                                    "ALL VERIFIED"
                                } else {
                                    "NOT VERIFIED"
                                }
                            );
                        }
                    }
                    if verification.as_ref().is_some_and(|v| !v.all_ok()) {
                        exit_code = 1;
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::PackageSurvey {
            root,
            keys,
            out,
            limit,
            deep,
        } => {
            let result = run_package_survey(&root, keys.as_deref(), out.as_deref(), limit, deep);
            match result {
                Ok(survey) => {
                    if cli.json {
                        print_json(&survey);
                    } else {
                        print_survey(&survey);
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::CatalogAudit {
            file,
            out,
            no_forks,
            only,
            detail,
        } => {
            let result = async {
                use lib::core::catalogaudit as audit;
                let github = audit::GitHub::new().map_err(|e| e.to_string())?;
                if !detail.is_empty() {
                    for name in &detail {
                        println!("{}\n", github.detail(name).await);
                    }
                    return Ok(());
                }
                let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
                let sources: Vec<serde_json::Value> =
                    serde_json::from_str(&text).map_err(|e| e.to_string())?;
                let mut rows = audit::audit(&sources, &only, !no_forks, &github)
                    .await
                    .map_err(|e| e.to_string())?;
                audit::sort_rows(&mut rows);
                if cli.json {
                    print_json(&rows);
                } else {
                    for line in audit::render(&rows) {
                        println!("{line}");
                    }
                }
                if let Some(out) = out {
                    std::fs::write(
                        out,
                        serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?,
                    )
                    .map_err(|e| e.to_string())?;
                }
                Ok::<(), String>(())
            }
            .await;
            if let Err(error) = result {
                print_summary(cli.json, "error", &error);
                exit_code = 1;
            }
        }
        Commands::NspExport {
            image,
            keys,
            base_offset,
            app,
            out,
            records,
            combine,
            allow_hash_mismatch,
        } => {
            // Titles stored on the SD card are exported when the card's root is given with --sd.
            let sd_root = cli.sd.clone();
            let result = (|| -> Result<Vec<lib::core::nspwrite::Written>, String> {
                use lib::core::{nand, nspwrite, sdstorage, titles};
                let wanted = u64::from_str_radix(app.trim_start_matches("0x"), 16)
                    .map_err(|_| format!("\"{app}\" is not a hex title id"))?;
                let selection = nspwrite::Selection::parse(&records).map_err(|e| e.to_string())?;
                let keys = nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let open = || nand::SplitImage::open(&image).map_err(|e| e.to_string());
                let mut raw = titles::load_from_system(open()?, base_offset, &keys)
                    .map_err(|e| e.to_string())?;
                let mut sd_files = None;
                if let Some(sd_root) = &sd_root {
                    let (seed, _) = sdstorage::read_seed_from_nand(open()?, base_offset, &keys)
                        .map_err(|e| e.to_string())?;
                    raw.ncm_sd_db = titles::read_sd_content_db(sd_root, &keys, &seed)
                        .map_err(|e| e.to_string())?;
                    let nintendo = sdstorage::nintendo_dir(sd_root).map_err(|e| e.to_string())?;
                    let sd_keys =
                        sdstorage::derive_sd_keys(&keys, &seed).map_err(|e| e.to_string())?;
                    sd_files = Some(nspwrite::SdFiles::new(nintendo, sd_keys));
                }
                let inventory = titles::inventory(&raw).map_err(|e| e.to_string())?;
                let certs = nspwrite::load_certificates(open()?, base_offset, &keys)
                    .map_err(|e| e.to_string())?;
                let packages =
                    nspwrite::plan(&raw, &inventory, wanted, &selection, &certs, combine)
                        .map_err(|e| e.to_string())?;
                if out.exists() {
                    return Err(format!("{} already exists", out.display()));
                }
                let mut builder = std::fs::DirBuilder::new();
                builder.recursive(true);
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
                builder.create(&out).map_err(|e| e.to_string())?;
                let mut written = Vec::new();
                for package in &packages {
                    eprintln!("[export] {}", package.file_name);
                    let result =
                        nand::with_partition_files(open()?, base_offset, &keys, "USER", |files| {
                            let mixed = nspwrite::MixedFiles {
                                nand: files,
                                sd: sd_files.as_ref(),
                            };
                            nspwrite::write_package(
                                &out,
                                package,
                                &mixed,
                                allow_hash_mismatch,
                                &mut |line| eprintln!("    {line}"),
                            )
                        })
                        .map_err(|e| e.to_string())?;
                    written.push(result);
                }
                Ok(written)
            })();
            match result {
                Ok(written) => {
                    for item in &written {
                        println!("{} ({} bytes)", item.path.display(), item.bytes);
                        for mismatch in &item.hash_mismatches {
                            println!("  warning: {mismatch}");
                        }
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::TitleInfo {
            image,
            keys,
            base_offset,
            package,
            app,
            icons_out,
        } => {
            let sd_root = cli.sd.clone();
            let result = (|| -> Result<Vec<lib::core::titleinfo::TitleInfo>, String> {
                use lib::core::titleinfo as ti;
                if image.is_none() && package.is_empty() {
                    return Err(
                        "Give --image (an emuMMC or card:LABEL) and/or --package FILE".into(),
                    );
                }
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let cache = icons_out
                    .as_ref()
                    .map(|dir| ti::IconCache::new(dir.clone()));
                let only = app
                    .as_deref()
                    .map(|a| {
                        u64::from_str_radix(a.trim_start_matches("0x"), 16)
                            .map_err(|_| "--app must be 16 hex digits".to_string())
                    })
                    .transpose()?;
                let mut all = Vec::new();
                if let Some(image) = &image {
                    all.extend(
                        ti::installed_titles_info(&ti::InstalledOptions {
                            image,
                            base_offset,
                            keys: &keys,
                            sd_root: sd_root.as_deref(),
                            sd_access: None,
                            only,
                            cache: cache.as_ref(),
                            on_event: None,
                        })
                        .map_err(|e| format!("{e:#}"))?,
                    );
                }
                for path in &package {
                    let found = ti::package_titles_info(path, &keys, cache.as_ref())
                        .map_err(|e| format!("{}: {e:#}", path.display()))?;
                    all.extend(found.into_iter().filter(|t| {
                        only.is_none_or(|id| {
                            u64::from_str_radix(&t.application_id, 16).ok() == Some(id)
                        })
                    }));
                }
                Ok(all)
            })();
            match result {
                Ok(list) => {
                    if cli.json {
                        print_json(&list);
                    } else {
                        print_title_infos(&list);
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::InstalledTitles {
            image,
            keys,
            base_offset,
            metadata,
        } => {
            let sd_root = cli.sd.clone();
            let result = (|| -> Result<lib::core::titles::Inventory, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let source =
                    lib::core::nand::SplitImage::open(&image).map_err(|e| e.to_string())?;
                let mut raw = lib::core::titles::load_from_system(source, base_offset, &keys)
                    .map_err(|e| e.to_string())?;
                // The SD card's own content database, when the card root is given with --sd.
                if let Some(sd) = &sd_root {
                    let seed = lib::core::nand::SplitImage::open(&image)
                        .and_then(|src| {
                            lib::core::sdstorage::read_seed_from_nand(src, base_offset, &keys)
                        })
                        .map(|(seed, _)| seed);
                    match seed
                        .and_then(|seed| lib::core::titles::read_sd_content_db(sd, &keys, &seed))
                    {
                        Ok(db) => raw.ncm_sd_db = db,
                        Err(error) => {
                            eprintln!("[note] SD-stored titles are not cross-checked: {error}")
                        }
                    }
                }
                lib::core::titles::inventory(&raw).map_err(|e| e.to_string())
            })();
            match result {
                Ok(inventory) => {
                    let infos = if metadata {
                        let loaded = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string());
                        let result = loaded.and_then(|k| {
                            lib::core::titleinfo::installed_titles_info(
                                &lib::core::titleinfo::InstalledOptions {
                                    image: &image,
                                    base_offset,
                                    keys: &k,
                                    sd_root: sd_root.as_deref(),
                                    sd_access: None,
                                    only: None,
                                    cache: None,
                                    on_event: None,
                                },
                            )
                            .map_err(|e| format!("{e:#}"))
                        });
                        match result {
                            Ok(list) => Some(list),
                            Err(error) => {
                                eprintln!("[note] titles metadata not read: {error}");
                                None
                            }
                        }
                    } else {
                        None
                    };
                    let names: std::collections::HashMap<&str, &str> = infos
                        .iter()
                        .flatten()
                        .filter(|i| !i.name.is_empty())
                        .map(|i| (i.application_id.as_str(), i.name.as_str()))
                        .collect();
                    if cli.json {
                        match &infos {
                            Some(titles) => print_json(&serde_json::json!({
                                "inventory": &inventory,
                                "titles": titles,
                            })),
                            None => print_json(&inventory),
                        }
                    } else {
                        for app in &inventory.apps {
                            println!(
                                "{}  {}{}(registered {}, listed v{}, requires v{})",
                                app.application_id,
                                names
                                    .get(app.application_id.as_str())
                                    .map_or(String::new(), |n| format!("{n}  ")),
                                if app.is_archived() {
                                    "[ARCHIVED]  "
                                } else {
                                    ""
                                },
                                app.registered_at,
                                app.listed_version.map_or("-".into(), |v| v.to_string()),
                                app.required_version.map_or("-".into(), |v| v.to_string())
                            );
                            for r in &app.records {
                                println!(
                                    "    {} {:<11} v{:<8} {:<14} {} NCA(s){}{}",
                                    r.title_id,
                                    r.kind,
                                    r.version,
                                    r.storage,
                                    r.contents.len(),
                                    if r.in_content_db == Some(false) {
                                        "  [NOT IN CONTENT DB]"
                                    } else {
                                        ""
                                    },
                                    r.ticket.as_ref().map_or(String::new(), |t| format!(
                                        "  ticket slot {} ({})",
                                        t.slot, t.key_type
                                    ))
                                );
                            }
                        }
                        let archived = inventory.apps.iter().filter(|a| a.is_archived()).count();
                        println!(
                            "\n{} application(s) ({} archived), {} ticket(s)",
                            inventory.apps.len(),
                            archived,
                            inventory.ticket_count
                        );
                        for w in &inventory.warnings {
                            println!("warning: {w}");
                        }
                        for u in &inventory.unreferenced_content_meta {
                            println!("unreferenced content meta: {u}");
                        }
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::SdLs {
            keys,
            verify,
            decrypt_save,
            out,
            image,
            base_offset,
        } => {
            let result = (|| -> Result<(), String> {
                use lib::core::sdstorage as sdx;
                let root = cli
                    .sd
                    .clone()
                    .ok_or("Give the card root with --sd".to_string())?;
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let nintendo = sdx::nintendo_dir(&root).map_err(|e| e.to_string())?;
                let source =
                    lib::core::nand::SplitImage::open(&image).map_err(|e| e.to_string())?;
                let (seed, private) = sdx::read_seed_from_nand(source, base_offset, &keys)
                    .map_err(|e| e.to_string())?;
                let token_ok =
                    sdx::check_card_token(&nintendo, &private).map_err(|e| e.to_string())?;
                if !token_ok {
                    eprintln!(
                        "[warning] the card's Contents/private does not match the NAND token"
                    );
                }
                let sd = sdx::derive_sd_keys(&keys, &seed).map_err(|e| e.to_string())?;
                if let Some(name) = &decrypt_save {
                    let out = out.as_ref().ok_or("--decrypt-save needs --out")?;
                    if out.exists() {
                        return Err(format!("{} already exists", out.display()));
                    }
                    let plain = sdx::read_save(&nintendo, name, &sd)
                        .map_err(|e| e.to_string())?
                        .ok_or(format!("No save {name} on the card"))?;
                    let mut options = std::fs::OpenOptions::new();
                    options.write(true).create_new(true);
                    #[cfg(unix)]
                    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                    std::io::Write::write_all(
                        &mut options.open(out).map_err(|e| e.to_string())?,
                        &plain,
                    )
                    .map_err(|e| e.to_string())?;
                    println!("{name} -> {} ({} bytes)", out.display(), plain.len());
                    return Ok(());
                }
                if let Some(limit) = verify {
                    let report =
                        sdx::verify(&nintendo, &keys, &seed, limit).map_err(|e| e.to_string())?;
                    print_json(&report);
                    return Ok(());
                }
                let saves = sdx::list_saves(&nintendo, &sd).map_err(|e| e.to_string())?;
                let content = sdx::list_registered(&nintendo, &sd).map_err(|e| e.to_string())?;
                if cli.json {
                    print_json(&serde_json::json!({
                        "nintendo": nintendo, "saves": saves, "content": content
                    }));
                } else {
                    println!("Nintendo folder: {}", nintendo.display());
                    for s in &saves {
                        println!(
                            "  save {}  {} bytes  {}",
                            s.name,
                            s.size_on_disk,
                            if s.header_valid {
                                "header ok"
                            } else {
                                "HEADER DOES NOT VALIDATE"
                            }
                        );
                    }
                    for c in &content {
                        println!(
                            "  nca  {}  {} bytes{}  {}",
                            c.content_id,
                            c.size_on_disk,
                            if c.split { " (split)" } else { "" },
                            if c.header_valid {
                                "header ok"
                            } else {
                                "HEADER DOES NOT VALIDATE"
                            }
                        );
                    }
                    println!("{} save(s), {} NCA(s)", saves.len(), content.len());
                }
                Ok(())
            })();
            if let Err(error) = result {
                print_summary(cli.json, "error", &error);
                exit_code = 1;
            }
        }
        Commands::InstallPlan {
            image,
            keys,
            base_offset,
            package,
            root,
            target,
            reinstall,
            allow_downgrade,
            limit,
        } => {
            let result = run_install_plan(
                &image,
                &keys,
                base_offset,
                &package,
                &root,
                &target,
                reinstall,
                allow_downgrade,
                limit,
            );
            match result {
                Ok(report) => {
                    if cli.json {
                        print_json(&report);
                    } else {
                        print_install_plans(&report);
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::UninstallPlan {
            image,
            keys,
            base_offset,
            title,
            keep_tickets,
            no_cascade,
        } => {
            let result = (|| -> Result<lib::core::uninstallplan::UninstallPlan, String> {
                let id = u64::from_str_radix(title.trim_start_matches("0x"), 16)
                    .map_err(|_| "--title must be 16 hex digits".to_string())?;
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let source =
                    lib::core::nand::SplitImage::open(&image).map_err(|e| e.to_string())?;
                let raw = lib::core::titles::load_from_system(source, base_offset, &keys)
                    .map_err(|e| e.to_string())?;
                let inventory = lib::core::titles::inventory(&raw).map_err(|e| e.to_string())?;
                Ok(lib::core::uninstallplan::plan(
                    &inventory,
                    id,
                    &lib::core::uninstallplan::UninstallOptions {
                        keep_tickets,
                        cascade: !no_cascade,
                    },
                ))
            })();
            match result {
                Ok(plan) => {
                    if cli.json {
                        print_json(&plan);
                    } else {
                        for (code, message) in &plan.refusals {
                            println!("REFUSED {code:?}: {message}");
                        }
                        for r in &plan.removes {
                            println!(
                                "remove {} {} v{}: delete {} content file(s), keep {}{}",
                                r.kind,
                                r.title_id,
                                r.version,
                                r.content_to_delete.len(),
                                r.content_kept.len(),
                                r.ticket_rights_id
                                    .as_ref()
                                    .map_or(String::new(), |t| format!(", ticket {t}"))
                            );
                        }
                        for step in &plan.steps {
                            println!(
                                "  {} {}",
                                if step.lab_verified {
                                    "[verified]  "
                                } else {
                                    "[unverified]"
                                },
                                step.description
                            );
                        }
                        for w in &plan.warnings {
                            println!("warning: {w}");
                        }
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::Install {
            image,
            keys,
            base_offset,
            package,
            reinstall,
            allow_downgrade,
            keep_required_system_version,
            apply,
            yes,
            delta_out,
            timestamp,
            minimal_image,
            target,
            sd_root,
        } => {
            let mode = DeltaMode {
                delta_out,
                minimal_image,
                timestamp,
            };
            let result = if target == "sd" {
                match &sd_root {
                    Some(root) => run_install_sd(
                        &image,
                        &keys,
                        base_offset,
                        &package,
                        reinstall,
                        allow_downgrade,
                        keep_required_system_version,
                        apply && yes,
                        &mode,
                        root,
                    ),
                    None => Err(anyhow::anyhow!("--target sd needs --sd-root")),
                }
            } else if target != "nand" {
                Err(anyhow::anyhow!("--target must be nand or sd, not {target}"))
            } else {
                run_install(
                    &image,
                    &keys,
                    base_offset,
                    &package,
                    reinstall,
                    allow_downgrade,
                    keep_required_system_version,
                    apply && yes,
                    &mode,
                )
            };
            if apply && !yes {
                eprintln!("[install] --apply needs --yes: nothing was written");
            }
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &format!("{error:#}"));
                    exit_code = 1;
                }
            }
        }
        Commands::Uninstall {
            image,
            keys,
            base_offset,
            title,
            keep_tickets,
            no_cascade,
            apply,
            yes,
            unverified_ok,
            delta_out,
            timestamp,
            minimal_image,
            sd_root,
        } => {
            let mode = DeltaMode {
                delta_out,
                minimal_image,
                timestamp,
            };
            let result = match &sd_root {
                Some(root) => run_uninstall_sd(
                    &image,
                    &keys,
                    base_offset,
                    &title,
                    keep_tickets,
                    no_cascade,
                    apply && yes,
                    unverified_ok,
                    &mode,
                    root,
                ),
                None => run_uninstall(
                    &image,
                    &keys,
                    base_offset,
                    &title,
                    keep_tickets,
                    no_cascade,
                    apply && yes,
                    unverified_ok,
                    &mode,
                ),
            };
            if apply && !yes {
                eprintln!("[uninstall] --apply needs --yes: nothing was written");
            }
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &format!("{error:#}"));
                    exit_code = 1;
                }
            }
        }
        Commands::DeltaInfo { file } => match delta_info(&file) {
            Ok(value) => {
                if cli.json {
                    print_json(&value);
                } else {
                    print_delta_info(&value);
                }
            }
            Err(error) => {
                print_summary(cli.json, "error", &format!("{error:#}"));
                exit_code = 1;
            }
        },
        Commands::DeltaApply { .. }
        | Commands::DeltaUndo { .. }
        | Commands::ElevatedApply { .. }
        | Commands::DeviceHash { .. }
        | Commands::HelperInstall { .. }
        | Commands::HelperUninstall
        | Commands::HelperStatus
        | Commands::HelperProtocol
        | Commands::ImageCopy { .. }
        | Commands::ImageVerify { .. }
        | Commands::LabFilesCapture { .. }
        | Commands::LabFilesDiff { .. }
        | Commands::LabFakeCard { .. }
        | Commands::LabFixtureOlder { .. }
        | Commands::LabFixtureModified { .. }
        | Commands::LabFixtureClean { .. }
        | Commands::LabRun { .. } => unreachable!("handled by run_workspace_free"),
        Commands::DeltaVerify { file, image } => match delta_verify(&file, &image) {
            Ok((value, ready)) => {
                print_json(&value);
                if !ready {
                    exit_code = 1;
                }
            }
            Err(error) => {
                print_summary(cli.json, "error", &format!("{error:#}"));
                exit_code = 1;
            }
        },
        Commands::Games { .. } | Commands::SelfUpdate { .. } | Commands::ClonePlan { .. } => {
            unreachable!("handled above")
        }
        Commands::Mcp {
            allow_write,
            allow_root,
            keys,
            main_label,
        } => {
            let server = lib::core::mcp::McpServer::new(lib::core::mcp::McpOptions {
                allow_write,
                roots: allow_root,
                main_label,
                default_keys: keys.map(|k| k.display().to_string()),
                any_path: false,
            });
            eprintln!(
                "[mcp] switch-sd-mgr {} ready ({})",
                env!("CARGO_PKG_VERSION"),
                if allow_write {
                    "write tools enabled"
                } else {
                    "read-only"
                }
            );
            let stdin = std::io::stdin();
            let mut stdout = std::io::stdout().lock();
            if let Err(error) = server.serve(stdin.lock(), &mut stdout) {
                eprintln!("[mcp] stopped: {error}");
                exit_code = 1;
            }
        }
        Commands::LibraryScan {
            config,
            root,
            keys,
            index,
            rescan,
            limit,
            folder,
            save_config,
        } => {
            let workspace = state.config_mgr.lock().unwrap().workspace_root.clone();
            match run_library_scan(
                &workspace,
                config,
                root,
                &keys,
                index,
                rescan,
                limit,
                folder,
                save_config,
            ) {
                Ok(report) => {
                    if cli.json {
                        print_json(&report);
                    } else {
                        print_library_scan(&report);
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::LibraryPlan {
            image,
            keys,
            base_offset,
            config,
            root,
            index,
            only,
            exclude,
            pin,
            include_dlc,
            include_installs,
            no_updates,
            storage,
            no_deep,
        } => {
            let workspace = state.config_mgr.lock().unwrap().workspace_root.clone();
            let sd_root = cli.sd.clone();
            let result = run_library_plan(
                &workspace,
                &image,
                &keys,
                base_offset,
                config,
                root,
                index,
                sd_root,
                (only, exclude, pin),
                (include_dlc, include_installs, no_updates, no_deep),
                &storage,
            );
            match result {
                Ok(output) => {
                    if cli.json {
                        print_json(&output);
                    } else {
                        print_library_plan(&output);
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::LabCapture {
            image,
            keys,
            base_offset,
            out,
            card_label,
        } => {
            let result = (|| -> Result<lib::core::lab::CaptureReport, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let sd_root = cli.sd.clone().or_else(|| {
                    card_label
                        .as_deref()
                        .and_then(lib::core::lab::card_mount_point)
                });
                let mut progress = |line: &str| eprintln!("{line}");
                lib::core::lab::capture(
                    &lib::core::lab::CaptureOptions {
                        image: &image,
                        base_offset,
                        keys: &keys,
                        out: &out,
                        sd_root: sd_root.as_deref(),
                        card_label: card_label.as_deref(),
                    },
                    &mut progress,
                )
                .map_err(|e| format!("{e:#}"))
            })();
            match result {
                Ok(report) => {
                    if cli.json {
                        print_json(&report);
                    } else {
                        println!(
                            "capture written to {}: {} saves, {} USER entries{}",
                            report.out,
                            report.saves,
                            report.user_registered,
                            report
                                .sd_files
                                .map_or(String::new(), |n| format!(", {n} SD files"))
                        );
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::LabDiff { before, after } => match lib::core::lab::diff(&before, &after) {
            Ok(diff) => {
                if cli.json {
                    print_json(&diff);
                } else {
                    print!("{}", lib::core::lab::render_text(&diff));
                }
            }
            Err(error) => {
                print_summary(cli.json, "error", &format!("{error:#}"));
                exit_code = 1;
            }
        },
        Commands::CardHealth {
            image,
            keys,
            base_offset,
            verify,
            verify_all,
            library_index,
            fix,
            delta_out,
        } => {
            let result = run_card_health(
                &image,
                &keys,
                base_offset,
                cli.sd.clone(),
                if verify_all { usize::MAX } else { verify },
                library_index.as_deref(),
                fix,
                delta_out.as_deref(),
            );
            match result {
                Ok((report, fixed)) => {
                    if cli.json {
                        print_json(
                            &serde_json::json!({ "report": report, "safe_fix_delta": fixed }),
                        );
                    } else {
                        print_health(&report, fixed.as_ref());
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &format!("{error:#}"));
                    exit_code = 1;
                }
            }
        }
        Commands::MovePlan {
            image,
            keys,
            base_offset,
            title,
            to,
        } => match run_move_plan(&image, &keys, base_offset, cli.sd.clone(), &title, &to) {
            Ok(plan) => {
                if cli.json {
                    print_json(&plan);
                } else {
                    print_move_plan(&plan);
                }
            }
            Err(error) => {
                print_summary(cli.json, "error", &format!("{error:#}"));
                exit_code = 1;
            }
        },
        Commands::Move {
            image,
            keys,
            base_offset,
            title,
            to,
            apply,
            yes,
            delta_out,
            timestamp,
            minimal_image,
            sd_root,
            fast,
        } => {
            let mode = DeltaMode {
                delta_out,
                minimal_image,
                timestamp,
            };
            if apply && !yes {
                eprintln!("[move] --apply needs --yes: nothing was written");
            }
            match run_move(
                &image,
                &keys,
                base_offset,
                sd_root,
                &title,
                Some(to.as_str()),
                None,
                apply && yes,
                fast,
                &mode,
            ) {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &format!("{error:#}"));
                    exit_code = 1;
                }
            }
        }
        Commands::MoveRepair {
            image,
            keys,
            base_offset,
            title,
            choice,
            apply,
            yes,
            delta_out,
            timestamp,
            minimal_image,
            sd_root,
            fast,
        } => {
            let mode = DeltaMode {
                delta_out,
                minimal_image,
                timestamp,
            };
            if apply && !yes {
                eprintln!("[move-repair] --apply needs --yes: nothing was written");
            }
            match run_move(
                &image,
                &keys,
                base_offset,
                sd_root,
                &title,
                None,
                Some(choice.as_str()),
                apply && yes,
                fast,
                &mode,
            ) {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &format!("{error:#}"));
                    exit_code = 1;
                }
            }
        }
        Commands::QueueAdd {
            queue,
            image,
            keys,
            sd_root,
            package,
            uninstall,
            to_sd,
            reinstall,
            allow_downgrade,
            keep_tickets,
            no_cascade,
            unverified_ok,
        } => {
            let result = queue_add(
                queue,
                &image,
                &keys,
                sd_root,
                &package,
                &uninstall,
                to_sd,
                reinstall,
                allow_downgrade,
                keep_tickets,
                !no_cascade,
                unverified_ok,
            );
            match result {
                Ok(ids) => {
                    if cli.json {
                        print_json(&ids);
                    } else {
                        println!("added {} step(s) to the queue (ids {ids:?})", ids.len());
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error.message);
                    exit_code = 1;
                }
            }
        }
        Commands::QueueList { queue } => {
            let path = queue.unwrap_or_else(lib::core::queue::default_path);
            match lib::core::queue::Queue::load(&path) {
                Ok(q) => {
                    if cli.json {
                        print_json(&q);
                    } else if q.items.is_empty() {
                        println!("The queue is empty.");
                    } else {
                        for item in &q.items {
                            println!(
                                "{:>3}  {:<48} {}",
                                item.id,
                                item.label(),
                                lib::core::queue::describe_state(item)
                            );
                        }
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error.message);
                    exit_code = 1;
                }
            }
        }
        Commands::QueueRun {
            queue,
            dry_run,
            apply,
            yes,
        } => {
            if apply && !yes && !dry_run {
                print_summary(
                    cli.json,
                    "error",
                    "--apply writes to the card: add --yes to confirm",
                );
                exit_code = 2;
            } else {
                let path = queue.unwrap_or_else(lib::core::queue::default_path);
                let options = lib::core::queue::RunOptions {
                    dry_run,
                    apply: apply && yes,
                    fault_at: None,
                };
                let executor = lib::core::queue::ApiExecutor::default();
                match lib::core::queue::run(&path, &executor, &options, &StderrProgress) {
                    Ok(report) => {
                        if cli.json {
                            print_json(&report);
                        } else {
                            print_queue_report(&report);
                        }
                    }
                    Err(error) => {
                        print_summary(cli.json, "error", &error.message);
                        exit_code = 1;
                    }
                }
            }
        }
        Commands::QueueClear { queue, all } => {
            let path = queue.unwrap_or_else(lib::core::queue::default_path);
            match lib::core::queue::Queue::load(&path).and_then(|mut q| {
                let removed = q.clear(all);
                q.save(&path).map(|_| removed)
            }) {
                Ok(removed) => println!(
                    "removed {removed} entr{}",
                    if removed == 1 { "y" } else { "ies" }
                ),
                Err(error) => {
                    print_summary(cli.json, "error", &error.message);
                    exit_code = 1;
                }
            }
        }
        Commands::NandSnapshotDiff { before, after } => {
            match lib::core::nand::diff_snapshots(&before, &after) {
                Ok(parts) => {
                    let value: serde_json::Map<String, serde_json::Value> = parts
                        .into_iter()
                        .map(|(name, d)| {
                            (
                                name,
                                serde_json::json!({
                                    "added": d.added, "removed": d.removed, "changed": d.changed,
                                }),
                            )
                        })
                        .collect();
                    print_json(&value);
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error.to_string());
                    exit_code = 1;
                }
            }
        }
        Commands::NandMapDiff { before, after } => {
            let result = (|| -> Result<serde_json::Value, String> {
                type Map = std::collections::BTreeMap<String, (u64, String)>;
                let load = |p: &PathBuf| -> Result<Map, String> {
                    serde_json::from_slice(&std::fs::read(p).map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())
                };
                let diff = lib::core::nand::diff_file_maps(&load(&before)?, &load(&after)?);
                Ok(serde_json::json!({
                    "added": diff.added, "removed": diff.removed, "changed": diff.changed,
                }))
            })();
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::Cards { main_label } => match lib::core::cards::list_cards(&main_label) {
            Ok(cards) => {
                if cli.json {
                    print_json(&cards);
                } else if cards.is_empty() {
                    println!("No USB cards attached.");
                } else {
                    for card in &cards {
                        println!(
                            "{}  {:>9.1} GB  {:12} {}",
                            card.device,
                            card.size_bytes as f64 / 1e9,
                            card.role,
                            card.model.as_deref().unwrap_or("")
                        );
                        for part in &card.partitions {
                            println!(
                                "    {}  {:>9.1} GB  {:6} {:12} {}{}",
                                part.device,
                                part.size_bytes as f64 / 1e9,
                                part.fstype.as_deref().unwrap_or("-"),
                                part.label.as_deref().unwrap_or("-"),
                                if part.emummc_partition {
                                    "[emuMMC] "
                                } else {
                                    ""
                                },
                                part.mounted_at.join(", ")
                            );
                        }
                    }
                }
            }
            Err(error) => {
                print_summary(cli.json, "error", &error.to_string());
                exit_code = 1;
            }
        },
        Commands::OverlayCheck { path } => match lib::core::ovlcheck::check_path(&path) {
            Ok(rows) => {
                if cli.json {
                    print_json(&rows);
                } else {
                    for row in &rows {
                        let verdict = match row.ams110_ready {
                            Some(true) => "AMS 1.10+ ready",
                            Some(false) => "FLAGGED (no LNY2 marker)",
                            None => "not an NRO",
                        };
                        println!(
                            "{:<44} {:>9.1} KB  {}",
                            row.file,
                            row.size_bytes as f64 / 1024.0,
                            verdict
                        );
                    }
                }
            }
            Err(error) => {
                print_summary(cli.json, "error", &error.to_string());
                exit_code = 1;
            }
        },
        Commands::NandExtract {
            image,
            keys,
            base_offset,
            paths,
            partition,
            out,
        } => {
            let result = (|| -> Result<Vec<String>, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let source =
                    lib::core::nand::SplitImage::open(&image).map_err(|e| e.to_string())?;
                let files = lib::core::nand::extract_partition_files(
                    source,
                    base_offset,
                    &keys,
                    &partition,
                    &paths,
                )
                .map_err(|e| e.to_string())?;
                std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                let mut lines = Vec::new();
                for (path, data) in files {
                    let name = path.trim_start_matches('/').replace('/', "_");
                    std::fs::write(out.join(&name), &data).map_err(|e| e.to_string())?;
                    lines.push(format!(
                        "{path} -> {} ({} bytes)",
                        out.join(&name).display(),
                        data.len()
                    ));
                }
                Ok(lines)
            })();
            match result {
                Ok(lines) => lines.iter().for_each(|line| println!("{line}")),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NandDiff {
            before,
            after,
            keys,
            base_offset,
            after_base_offset,
            files_only,
        } => {
            let after_base = after_base_offset.unwrap_or(base_offset);
            let result = (|| -> Result<serde_json::Value, String> {
                let keys = lib::core::nand::Keys::load(&keys).map_err(|e| e.to_string())?;
                let open = |path: &PathBuf| {
                    lib::core::nand::SplitImage::open(path).map_err(|e| e.to_string())
                };
                let (mut a, mut b) = (open(&before)?, open(&after)?);
                let partitions = if files_only {
                    Vec::new()
                } else {
                    lib::core::nand::diff_partitions(&mut a, base_offset, &mut b, after_base)
                        .map_err(|e| e.to_string())?
                };
                let before_files =
                    lib::core::nand::system_file_map(open(&before)?, base_offset, &keys)
                        .map_err(|e| e.to_string())?;
                let after_files =
                    lib::core::nand::system_file_map(open(&after)?, after_base, &keys)
                        .map_err(|e| e.to_string())?;
                let files = lib::core::nand::diff_file_maps(&before_files, &after_files);
                let version = |path: &PathBuf, base: u64| {
                    lib::core::nand::read_firmware(open(path).ok()?, base, &keys, "image")
                        .ok()
                        .and_then(|r| r.version.map(|v| v.as_triplet()))
                };
                Ok(serde_json::json!({
                    "before_firmware": version(&before, base_offset),
                    "after_firmware": version(&after, after_base),
                    "partitions": partitions,
                    "system_files": {
                        "before": before_files.len(),
                        "after": after_files.len(),
                        "added": files.added,
                        "removed": files.removed,
                        "changed": files.changed,
                    },
                }))
            })();
            match result {
                Ok(value) => print_json(&value),
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::NandInfo {
            image,
            sd,
            disk,
            keys,
            base_offset,
        } => {
            let result = nand_report(image, sd, disk, keys, base_offset);
            match result {
                Ok(report) => {
                    if cli.json {
                        print_json(&report);
                    } else {
                        println!("Source: {}", report.source);
                        match &report.version {
                            Some(version) => println!(
                                "Firmware: {} (display {:?})",
                                version.as_triplet(),
                                version.display_version
                            ),
                            None => println!("Firmware: not found"),
                        }
                        println!("{}", report.note);
                    }
                    if report.version.is_none() {
                        exit_code = 1;
                    }
                }
                Err(error) => {
                    print_summary(cli.json, "error", &error);
                    exit_code = 1;
                }
            }
        }
        Commands::Plan { ids } => match lib::plan_updates_logic(&state, ids).await {
            Ok(report) => {
                if cli.json {
                    print_json(&report);
                } else {
                    for item in &report {
                        println!(
                            "{} {} -> {}",
                            item["id"].as_str().unwrap_or("?"),
                            item["release"].as_str().unwrap_or("?"),
                            item["main_asset"].as_str().unwrap_or("?")
                        );
                    }
                    print_json(&report);
                }
            }
            Err(error) => {
                print_summary(cli.json, "error", &error);
                exit_code = 1;
            }
        },
        Commands::Preflight { path } => {
            let root = path.unwrap_or_else(|| state.config_mgr.lock().unwrap().sd_root.clone());
            let report =
                lib::core::preflight::run_preflight(&root, &lib::core::preflight::SystemProbe);
            if cli.json {
                print_json(&report);
            } else {
                println!("Preflight for {} ({:?})", report.root, report.state);
                for finding in &report.findings {
                    println!(
                        "[{:?}] {}{}",
                        finding.severity,
                        finding.title,
                        if finding.detail.is_empty() {
                            String::new()
                        } else {
                            format!(" - {}", finding.detail)
                        }
                    );
                }
                for step in &report.next_steps {
                    println!("  next: {step}");
                }
            }
            if report.summary.fail > 0 {
                exit_code = 1;
            }
        }
        Commands::List => match lib::check_updates_logic(&state).await {
            Ok(results) => {
                let installed: Vec<_> = results
                    .into_iter()
                    .filter(|result| result["installed"].as_bool().unwrap_or(false))
                    .collect();
                if cli.json {
                    print_json(&installed);
                } else {
                    for result in &installed {
                        println!(
                            "- {} (v{})",
                            result["name"].as_str().unwrap_or("Unknown"),
                            result["local_version"].as_str().unwrap_or("")
                        );
                    }
                }
            }
            Err(error) => {
                print_summary(cli.json, "error", &error);
                exit_code = 1;
            }
        },
        Commands::Sync => match state.config_mgr.lock().unwrap().apply_custom_stuff() {
            Ok(files) => {
                let message = format!("Mirrored {} files from Custom_stuff.", files.len());
                print_summary(cli.json, "success", &message);
            }
            Err(error) => {
                let message = format!("Sync failed: {error}");
                print_summary(cli.json, "error", &message);
                exit_code = 1;
            }
        },
    }

    std::process::exit(exit_code);
}

#[cfg(test)]
mod cli_help_tests {
    use super::*;
    use clap::CommandFactory;

    fn walk(command: &clap::Command, path: &str, problems: &mut Vec<String>) {
        for sub in command.get_subcommands() {
            let name = format!("{path} {}", sub.get_name());
            if sub.get_name() == "help" {
                continue;
            }
            let about = sub.get_about().map(|a| a.to_string()).unwrap_or_default();
            if about.trim().is_empty() {
                problems.push(format!("`{name}` has no one-line description"));
            }
            for arg in sub.get_arguments() {
                let id = arg.get_id().as_str();
                if matches!(id, "help" | "version") {
                    continue;
                }
                if arg
                    .get_help()
                    .map(|h| h.to_string())
                    .unwrap_or_default()
                    .trim()
                    .is_empty()
                {
                    problems.push(format!("`{name}`: `{id}` has no help text"));
                }
                // The same thing is called the same everywhere.
                for (id_name, long) in [
                    ("image", "image"),
                    ("keys", "keys"),
                    ("base_offset", "base-offset"),
                    ("delta_out", "delta-out"),
                ] {
                    if id == id_name && arg.get_long() != Some(long) {
                        problems.push(format!("`{name}`: --{id} should be spelled --{long}"));
                    }
                }
            }
            walk(sub, &name, problems);
        }
    }

    /// Building the whole command tree needs more stack than a test thread has by default.
    fn on_big_stack(test: impl FnOnce() + Send + 'static) {
        std::thread::Builder::new()
            .stack_size(32 * 1024 * 1024)
            .spawn(test)
            .unwrap()
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    }

    #[test]
    fn every_command_line_command_and_flag_has_help_and_shared_flags_have_one_spelling() {
        on_big_stack(every_command_has_help);
    }

    fn every_command_has_help() {
        let mut problems = Vec::new();
        walk(&command_with_help(), "switch-sd-mgr", &mut problems);
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        // The mcp help lists the write tools from the tool list (it cannot drift).
        let mcp = Cli::command();
        let sub = mcp.find_subcommand("mcp").unwrap();
        let allow = sub
            .get_arguments()
            .find(|a| a.get_id() == "allow_write")
            .unwrap();
        let long = allow
            .get_long_help()
            .map(|h| h.to_string())
            .unwrap_or_default();
        for name in lib::core::mcp::write_tool_names() {
            assert!(long.contains(name), "mcp --allow-write help misses {name}");
        }
    }

    #[test]
    fn games_and_self_update_are_listed_in_the_top_level_help() {
        on_big_stack(top_level_commands);
    }

    fn top_level_commands() {
        let cli = Cli::command();
        for name in ["games", "self-update", "mcp", "move-repair"] {
            assert!(cli.find_subcommand(name).is_some(), "{name}");
        }
        // `games` hands every word after it (flags included, even --help) to its own generated parser.
        for words in [
            vec!["x", "games", "--help"],
            vec!["x", "games", "install-plan", "--image", "card:X", "--json"],
            vec!["x", "--json", "games", "move-plan", "--to", "sd"],
        ] {
            let parsed = Cli::try_parse_from(&words).unwrap_or_else(|e| panic!("{words:?}: {e}"));
            match parsed.command {
                Some(Commands::Games { args }) => {
                    assert_eq!(
                        args.len(),
                        words.iter().skip_while(|w| **w != "games").count() - 1
                    );
                }
                _ => panic!("{words:?} is not the games command"),
            }
        }
        // move-repair takes the plain choice names, and `--direction` stays as a hidden alias.
        let repair = cli.find_subcommand("move-repair").unwrap();
        let choice = repair
            .get_arguments()
            .find(|a| a.get_id() == "choice")
            .unwrap();
        assert_eq!(choice.get_long(), Some("choice"));
        assert!(
            choice
                .get_all_aliases()
                .is_some_and(|a| a.contains(&"direction"))
        );
        assert!(
            Cli::try_parse_from([
                "x",
                "move-repair",
                "--image",
                "a",
                "--keys",
                "k",
                "--title",
                "01",
                "--direction",
                "forward"
            ])
            .is_ok()
        );
        assert!(
            Cli::try_parse_from([
                "x",
                "move-repair",
                "--image",
                "a",
                "--keys",
                "k",
                "--title",
                "01",
                "--choice",
                "keep-on-console"
            ])
            .is_ok()
        );
        assert_eq!(
            Cli::try_parse_from([
                "x",
                "move-repair",
                "--image",
                "a",
                "--keys",
                "k",
                "--title",
                "01"
            ])
            .err()
            .map(|e| e.exit_code()),
            Some(2)
        );
    }

    // ---------------------------------------------------------------------------------------------
    // Help that tells the truth: no command, flag, file or script in any help text may be missing.

    /// Every command of the tree, with its path ("backup create"), skipping clap's own `help`.
    fn all_commands(command: &clap::Command, prefix: &str, out: &mut Vec<(String, clap::Command)>) {
        for sub in command.get_subcommands() {
            if sub.get_name() == "help" {
                continue;
            }
            let path = if prefix.is_empty() {
                sub.get_name().to_string()
            } else {
                format!("{prefix} {}", sub.get_name())
            };
            out.push((path.clone(), sub.clone()));
            all_commands(sub, &path, out);
        }
    }

    fn long_flags(command: &clap::Command) -> Vec<String> {
        let mut flags = Vec::new();
        for arg in command.get_arguments() {
            if let Some(long) = arg.get_long() {
                flags.push(long.to_string());
            }
            for alias in arg.get_all_aliases().into_iter().flatten() {
                flags.push(alias.to_string());
            }
        }
        flags
    }

    /// Every help string of a command (not of its subcommands): description, long description, the
    /// text after the help and the help of each argument.
    fn help_of(command: &clap::Command) -> String {
        let mut text = String::new();
        for part in [
            command.get_about(),
            command.get_long_about(),
            command.get_after_help(),
            command.get_after_long_help(),
        ]
        .into_iter()
        .flatten()
        {
            text.push_str(&part.to_string());
            text.push('\n');
        }
        for arg in command.get_arguments() {
            for part in [arg.get_help(), arg.get_long_help()].into_iter().flatten() {
                text.push_str(&part.to_string());
                text.push('\n');
            }
        }
        text
    }

    /// The command line of an example, with `<placeholders>` replaced by one plain word.
    fn example_words(line: &str) -> Vec<String> {
        let mut plain = String::new();
        let mut depth = 0;
        for c in line.chars() {
            match c {
                '<' => {
                    depth += 1;
                    if depth == 1 {
                        plain.push_str("PLACEHOLDER");
                    }
                }
                '>' if depth > 0 => depth -= 1,
                _ if depth > 0 => {}
                _ => plain.push(c),
            }
        }
        plain.split_whitespace().map(str::to_string).collect()
    }

    fn repo_root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    #[test]
    fn every_command_has_a_one_line_description_and_a_long_help_with_an_example() {
        on_big_stack(|| {
            let mut commands = Vec::new();
            all_commands(&command_with_help(), "", &mut commands);
            assert!(
                commands.len() > 80,
                "the whole tree is walked ({})",
                commands.len()
            );
            let mut problems = Vec::new();
            for (path, command) in &commands {
                if command.is_hide_set() {
                    continue;
                }
                let about = command
                    .get_about()
                    .map(ToString::to_string)
                    .unwrap_or_default();
                if about.trim().is_empty() || about.contains('\n') || about.chars().count() > 100 {
                    problems.push(format!("`{path}`: the one-line description is missing, multi-line or over 100 characters: {about:?}"));
                }
                let long = command
                    .get_long_about()
                    .map(ToString::to_string)
                    .unwrap_or_default();
                let has_example = long.contains("Example")
                    && long.lines().any(|l| {
                        l.starts_with("  switch-sd-mgr ") || l.starts_with("  sudo switch-sd-mgr ")
                    });
                if !has_example {
                    problems.push(format!("`{path}`: the long help has no example line"));
                }
            }
            // The generated `games` commands carry the same: a title and an example.
            let games = gamescli::command();
            let mut generated = Vec::new();
            all_commands(&games, "games", &mut generated);
            assert!(generated.len() > 40, "{}", generated.len());
            for (path, command) in &generated {
                let about = command
                    .get_about()
                    .map(ToString::to_string)
                    .unwrap_or_default();
                if about.trim().is_empty() || about.contains('\n') {
                    problems.push(format!("`{path}`: no one-line description"));
                }
                let long = command
                    .get_long_about()
                    .map(ToString::to_string)
                    .unwrap_or_default();
                if !long.contains("Example:") || !long.contains("switch-sd-mgr games ") {
                    problems.push(format!("`{path}`: the long help has no example"));
                }
            }
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        });
    }

    #[test]
    fn every_example_in_the_help_parses_with_the_real_command_tree() {
        on_big_stack(|| {
            let mut problems = Vec::new();
            let tree = command_with_help();
            for entry in clihelp::TABLE {
                assert!(!entry.examples.is_empty(), "{} has no example", entry.path);
                for line in entry.examples {
                    let mut words = example_words(line);
                    if words.first().map(String::as_str) == Some("sudo") {
                        words.remove(0);
                    }
                    if words.first().map(String::as_str) != Some("switch-sd-mgr") {
                        problems.push(format!("`{line}` does not start with the program name"));
                        continue;
                    }
                    if let Err(error) = tree.clone().try_get_matches_from(&words) {
                        // `--help` prints help and is not an error for this purpose.
                        if error.kind() != clap::error::ErrorKind::DisplayHelp {
                            problems.push(format!("`{line}` does not parse: {}", error.kind()));
                        }
                    }
                }
            }
            // The generated `games` examples too.
            let games = gamescli::command();
            let mut generated = Vec::new();
            all_commands(&games, "games", &mut generated);
            for (path, command) in &generated {
                let long = command
                    .get_long_about()
                    .map(ToString::to_string)
                    .unwrap_or_default();
                for line in long
                    .lines()
                    .filter(|l| l.starts_with("  switch-sd-mgr games "))
                {
                    let mut words = example_words(line);
                    words.remove(0); // the program name
                    if let Err(error) = games.clone().try_get_matches_from(&words) {
                        problems.push(format!(
                            "`{path}`: `{line}` does not parse: {}",
                            error.kind()
                        ));
                    }
                }
            }
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        });
    }

    /// Words that look like a command of this program but are ordinary names (never commands).
    /// Hyphenated words in help text that are not commands (the lab scenarios are named like commands but are arguments of `lab-run`).
    const KEBAB_NOT_COMMANDS: [&str; 16] = [
        "sd-mgr",
        "sd-manager",
        "sd-backups",
        "title-id",
        "care-install",
        "care-replace",
        "care-refuse-changed",
        "care-nothing-to-do",
        "care-themes",
        "care-set-up",
        "care-tidy",
        "boot-menu",
        "care-firmware",
        "care-firmware-force",
        "care-interrupt",
        "emummc-files",
    ];

    #[test]
    fn no_help_text_names_a_command_flag_file_or_script_that_does_not_exist() {
        on_big_stack(|| {
            let tree = command_with_help();
            let games = gamescli::command();
            let mut commands = Vec::new();
            all_commands(&tree, "", &mut commands);
            let mut generated = Vec::new();
            all_commands(&games, "games", &mut generated);
            let mut names: std::collections::BTreeSet<String> = commands
                .iter()
                .map(|(p, _)| p.clone())
                .chain(generated.iter().map(|(p, _)| p.clone()))
                .collect();
            // A subcommand is also known by its own name inside `games` help (`install-plan`).
            for (path, _) in &generated {
                names.insert(path.trim_start_matches("games ").to_string());
            }
            let first_segments: std::collections::BTreeSet<&str> = names
                .iter()
                .filter_map(|n| n.split(['-', ' ']).next())
                .filter(|s| s.len() > 2)
                .collect();
            let globals = ["workspace", "sd", "rcm", "json", "help", "version"];
            let mut texts: Vec<(String, String, Vec<String>)> = Vec::new();
            for (path, command) in commands.iter().chain(generated.iter()) {
                texts.push((path.clone(), help_of(command), long_flags(command)));
            }
            // The MCP server's own descriptions are help too.
            for tool in lib::core::mcp::all_tools() {
                let mut text = format!("{} {}\n", tool.title, tool.description);
                if let Some(props) = tool.schema["properties"].as_object() {
                    for def in props.values() {
                        text.push_str(def["description"].as_str().unwrap_or(""));
                        text.push('\n');
                    }
                }
                texts.push((format!("mcp tool {}", tool.name), text, Vec::new()));
            }
            let every_flag: std::collections::BTreeSet<String> = commands
                .iter()
                .chain(generated.iter())
                .flat_map(|(_, c)| long_flags(c))
                .chain(globals.iter().map(|g| g.to_string()))
                .collect();
            let tool_flags: std::collections::BTreeSet<String> = lib::core::mcp::all_tools()
                .iter()
                .flat_map(|t| {
                    t.schema["properties"]
                        .as_object()
                        .map(|p| p.keys().cloned().collect::<Vec<_>>())
                        .unwrap_or_default()
                })
                .collect();
            let mut problems = Vec::new();
            for (owner, text, own_flags) in &texts {
                for line in text.lines() {
                    let is_example = line.starts_with("  switch-sd-mgr ")
                        || line.starts_with("  sudo ")
                        || line.trim_start().starts_with("switch-sd-mgr ");
                    // Flags: on this command, a global, or on a command named in the same line or
                    // anywhere in the same help text (a flag of the command it points to).
                    for word in
                        line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                    {
                        let Some(flag) = word.strip_prefix("--") else {
                            continue;
                        };
                        if flag.is_empty() || !flag.starts_with(|c: char| c.is_ascii_lowercase()) {
                            continue;
                        }
                        let kebab = flag.replace('_', "-");
                        let known = own_flags.contains(&kebab)
                            || globals.contains(&kebab.as_str())
                            || (owner.starts_with("mcp tool")
                                && tool_flags.contains(&flag.replace('-', "_")))
                            || (every_flag.contains(&kebab)
                                && mentions_a_command_with(&commands, &generated, text, &kebab));
                        if !known {
                            problems.push(format!(
                                "{owner}: names the flag `--{flag}`, which does not exist there"
                            ));
                        }
                    }
                    if is_example {
                        continue;
                    }
                    // Commands: a word that starts like one of ours must be one of ours.
                    for raw in line.split_whitespace() {
                        let token = raw.trim_matches(|c: char| {
                            !(c.is_ascii_alphanumeric()
                                || c == '-'
                                || c == '_'
                                || c == '.'
                                || c == '/')
                        });
                        if token.contains(['.', '/'])
                            || token.starts_with('-')
                            || !token.contains('-')
                        {
                            continue;
                        }
                        if !token
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                        {
                            continue;
                        }
                        let first = token.split('-').next().unwrap_or("");
                        if first_segments.contains(first)
                            && !names.contains(token)
                            && !KEBAB_NOT_COMMANDS.contains(&token)
                            && !token.starts_with("move-to")
                        {
                            problems.push(format!(
                                "{owner}: names the command `{token}`, which does not exist"
                            ));
                        }
                    }
                    // Files and scripts.
                    for raw in line.split_whitespace() {
                        let token = raw.trim_matches(|c: char| {
                            !(c.is_ascii_alphanumeric()
                                || c == '-'
                                || c == '_'
                                || c == '.'
                                || c == '/')
                        });
                        let lower = token.to_ascii_lowercase();
                        // (written in two parts so this test does not name the removed folder itself)
                        if lower.starts_with(&["tools/", "card"].concat())
                            || lower.starts_with("tools/lab")
                            || lower.starts_with("tools/research")
                        {
                            problems
                                .push(format!("{owner}: points at `{token}`, which was removed"));
                        }
                        if [".sh", ".py", ".ps1", ".bat"]
                            .iter()
                            .any(|e| lower.ends_with(e))
                        {
                            problems.push(format!(
                                "{owner}: names the script `{token}`; the product has no scripts"
                            ));
                        }
                        for tracked in ["docs/", "src/", "src-tauri/", ".claude/", ".github/"] {
                            if token.starts_with(tracked)
                                && token.contains('.')
                                && !repo_root().join(token).exists()
                            {
                                problems.push(format!(
                                    "{owner}: points at `{token}`, which does not exist"
                                ));
                            }
                        }
                    }
                }
            }
            problems.sort();
            problems.dedup();
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        });
    }

    /// Whether `text` names (in backticks or as a word) a command that has the flag `flag`.
    fn mentions_a_command_with(
        commands: &[(String, clap::Command)],
        generated: &[(String, clap::Command)],
        text: &str,
        flag: &str,
    ) -> bool {
        commands
            .iter()
            .chain(generated.iter())
            .any(|(path, command)| {
                let name = path.trim_start_matches("games ");
                let last = name.rsplit(' ').next().unwrap_or(name);
                long_flags(command).iter().any(|f| f == flag)
                    && text
                        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                        .any(|w| w == name || w == last)
            })
    }

    #[test]
    fn the_table_of_examples_names_only_commands_that_exist_and_each_exactly_once() {
        on_big_stack(|| {
            let mut commands = Vec::new();
            all_commands(&Cli::command(), "", &mut commands);
            let known: std::collections::BTreeSet<&str> =
                commands.iter().map(|(p, _)| p.as_str()).collect();
            let mut seen = std::collections::BTreeSet::new();
            for entry in clihelp::TABLE {
                assert!(
                    known.contains(entry.path),
                    "the table names `{}`, which is not a command",
                    entry.path
                );
                assert!(
                    seen.insert(entry.path),
                    "`{}` is in the table twice",
                    entry.path
                );
            }
            let missing: Vec<&&str> = known.iter().filter(|k| !seen.contains(**k)).collect();
            assert!(
                missing.is_empty(),
                "no one-line description or example for {missing:?}"
            );
        });
    }

    #[test]
    fn a_usage_mistake_exits_2_and_the_older_commands_keep_the_three_part_errors() {
        on_big_stack(|| {
            // Wrong arguments are clap's usage errors: exit status 2 for every command, old and new.
            for words in [
                vec!["x", "delta-info"],
                vec!["x", "nand-info", "--nope"],
                vec!["x", "queue-run", "--bogus"],
                vec!["x", "image-verify", "only-the-image"],
                vec!["x", "no-such-command"],
            ] {
                let error = command_with_help()
                    .try_get_matches_from(&words)
                    .unwrap_err();
                assert_eq!(error.exit_code(), 2, "{words:?}");
            }
            // The text-only errors of the older commands are classified, not one generic text.
            let a = lib::core::api::plain_from_message("No such file or directory (os error 2)");
            let b = lib::core::api::plain_from_message("Permission denied (os error 13)");
            assert_ne!(a.what_to_do, b.what_to_do);
        });
    }

    #[test]
    fn the_readme_command_table_lists_real_commands_and_every_command_is_in_the_readme() {
        on_big_stack(|| {
            let readme = std::fs::read_to_string(repo_root().join("README.md")).unwrap();
            let mut commands = Vec::new();
            all_commands(&Cli::command(), "", &mut commands);
            let paths: std::collections::BTreeSet<String> =
                commands.iter().map(|(p, _)| p.clone()).collect();
            let last_segments: std::collections::BTreeSet<String> = paths
                .iter()
                .filter_map(|p| p.rsplit(' ').next().map(str::to_string))
                .collect();
            // The first column of the command table.
            let table: Vec<&str> = readme
                .lines()
                .skip_while(|l| !l.starts_with("| Command | Arguments | Behavior |"))
                .skip(2)
                .take_while(|l| l.starts_with('|'))
                .collect();
            assert!(
                table.len() > 40,
                "the README command table was not found ({} rows)",
                table.len()
            );
            let mut problems = Vec::new();
            for row in &table {
                let first = row.split('|').nth(1).unwrap_or("");
                for token in first.split('`').skip(1).step_by(2) {
                    if !paths.contains(token) && !last_segments.contains(token) {
                        problems.push(format!(
                            "the README table lists `{token}`, which is not a command"
                        ));
                    }
                }
            }
            for (path, command) in &commands {
                if command.is_hide_set() {
                    continue;
                }
                if !readme.contains(path.as_str()) {
                    problems.push(format!("the README never mentions the command `{path}`"));
                }
            }
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        });
    }
}
