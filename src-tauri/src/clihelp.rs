// ./src-tauri/src/clihelp.rs
//! The one-line description and the examples of every command-line command, in one table.
//! Operational Notes: the long descriptions live in the doc comments of `Commands` in `main.rs`; this
//! table adds, for each command, a one-line `about` (what the command list shows) and one or more
//! examples (the end of `<command> --help`). The long text stays as the long help. A test in `main.rs`
//! parses every example with the real command tree, so an example cannot name a flag or a command that
//! does not exist, and another checks that every command has both. `switch-sd-mgr` in the examples is
//! the program file (`Switch_SD_Manager` in the portable package).
use clap::Command;

/// `(command path, one-line description, examples)`. A path with a space is a subcommand.
pub struct Entry {
    pub path: &'static str,
    pub about: &'static str,
    pub examples: &'static [&'static str],
}

const fn e(path: &'static str, about: &'static str, examples: &'static [&'static str]) -> Entry {
    Entry {
        path,
        about,
        examples,
    }
}

pub const TABLE: &[Entry] = &[
    e(
        "check",
        "Check every source for a newer release (nothing is installed)",
        &[
            "switch-sd-mgr check",
            "switch-sd-mgr check --id atmosphere --json",
        ],
    ),
    e(
        "update",
        "Install the newer releases of the chosen sources",
        &[
            "switch-sd-mgr update atmosphere hekate",
            "switch-sd-mgr update --all",
        ],
    ),
    e(
        "doctor",
        "Check that the workspace is complete (no network, nothing changed)",
        &["switch-sd-mgr doctor", "switch-sd-mgr doctor --json"],
    ),
    e(
        "nand-info",
        "Read the installed firmware version from an emuMMC or NAND image",
        &[
            "switch-sd-mgr nand-info --image rawnand.bin.00 --keys prod.keys",
            "switch-sd-mgr nand-info --sd /media/me/SWITCHTEST",
        ],
    ),
    e(
        "firmware-db",
        "Show the content database records a firmware folder implies",
        &["switch-sd-mgr firmware-db --dir SD/firmware --keys prod.keys"],
    ),
    e(
        "nca-romfs",
        "List or extract the files inside an NCA",
        &[
            "switch-sd-mgr nca-romfs --nca boot.nca --keys prod.keys",
            "switch-sd-mgr nca-romfs --nca boot.nca --keys prod.keys --out boot-files",
        ],
    ),
    e(
        "nand-partition",
        "Write one decrypted raw partition of an emuMMC to a file",
        &[
            "switch-sd-mgr nand-partition --image card:SWITCHTEST --keys prod.keys --name BCPKG2-1-Normal-Main --bis-key bis_key_00 --out bcpkg2.bin",
        ],
    ),
    e(
        "firmware-boot",
        "Check an emuMMC's boot partitions against a firmware folder",
        &[
            "switch-sd-mgr firmware-boot --dir SD/firmware --keys prod.keys --image card:SWITCHTEST --hardware mariko",
        ],
    ),
    e(
        "save-verify",
        "Verify a save container (header hash, signature, every hash level)",
        &["switch-sd-mgr save-verify --save 8000000000000120 --keys prod.keys"],
    ),
    e(
        "save-read",
        "Copy one file out of a save container",
        &["switch-sd-mgr save-read --save save.bin --path /meta/info --out info.bin"],
    ),
    e(
        "save-ls",
        "List the files inside a save container",
        &["switch-sd-mgr save-ls --save save.bin"],
    ),
    e(
        "save-diff",
        "Compare two saves file by file",
        &["switch-sd-mgr save-diff --before before.bin --after after.bin"],
    ),
    e(
        "save-replace",
        "Write a new save with one file's content replaced",
        &[
            "switch-sd-mgr save-replace --save save.bin --path /meta/info --data new-info.bin --keys prod.keys --out save-new.bin",
        ],
    ),
    e(
        "save-edit",
        "Write a new save after a batch of edits",
        &[
            "switch-sd-mgr save-edit --save save.bin --keys prod.keys --out save-new.bin --delete /old/file",
        ],
    ),
    e(
        "nand-ls",
        "List a folder of the console's SYSTEM or USER partition",
        &["switch-sd-mgr nand-ls --image card:SWITCHTEST --keys prod.keys --path /save"],
    ),
    e(
        "repair-content-folders",
        "Build the delta that rewrites game folders the way the console does",
        &[
            "switch-sd-mgr repair-content-folders --image card:SWITCHTEST --keys prod.keys --delta-out repair.delta",
        ],
    ),
    e(
        "fat-dump",
        "Show the raw folder entries of the SYSTEM or USER partition",
        &[
            "switch-sd-mgr fat-dump --image card:SWITCHTEST --keys prod.keys --path /Contents/registered",
        ],
    ),
    e(
        "firmware-install",
        "Plan (or, on an image copy, write) an offline firmware install",
        &[
            "switch-sd-mgr firmware-install --image emummc-copy.img --dir SD/firmware --keys prod.keys --hardware mariko",
            "switch-sd-mgr firmware-install --image emummc-copy.img --dir SD/firmware --keys prod.keys --hardware mariko --apply --yes",
        ],
    ),
    e(
        "nca-decrypt",
        "Write the decrypted sections of an NCA to a folder",
        &["switch-sd-mgr nca-decrypt --nca game.nca --keys prod.keys --out nca-sections"],
    ),
    e(
        "nca-scan",
        "List the NCAs of a content folder with their size and type",
        &[
            "switch-sd-mgr nca-scan --dir /media/me/SWITCH_SD/Nintendo/Contents/registered --keys prod.keys",
        ],
    ),
    e(
        "nand-file-map",
        "Write a map (path, size, hash) of a partition's files",
        &["switch-sd-mgr nand-file-map --image card:SWITCHTEST --keys prod.keys --out before.json"],
    ),
    e(
        "nand-snapshot",
        "Record every file of the SYSTEM and USER partitions in a new folder",
        &[
            "switch-sd-mgr nand-snapshot --image card:SWITCHTEST --keys prod.keys --out snapshot-before",
        ],
    ),
    e(
        "nsp-inspect",
        "List what a game package (NSP, XCI, NSZ, XCZ) contains",
        &[
            "switch-sd-mgr nsp-inspect --file Game.nsp",
            "switch-sd-mgr nsp-inspect --file Game.nsp --keys prod.keys --deep",
        ],
    ),
    e(
        "package-verify",
        "Check a game package against its own content ids, reading it once",
        &["switch-sd-mgr package-verify --file Game.nsp --keys prod.keys"],
    ),
    e(
        "package-survey",
        "Summarise every package found below a folder (headers only)",
        &["switch-sd-mgr package-survey --root /games --keys prod.keys"],
    ),
    e(
        "library-scan",
        "Index the package folders by what the packages are",
        &[
            "switch-sd-mgr library-scan --root /games --keys prod.keys",
            "switch-sd-mgr library-scan --root /games --root /more-games --keys prod.keys --save-config",
            "switch-sd-mgr library-scan --config library.json --keys prod.keys --folder Games",
        ],
    ),
    e(
        "library-plan",
        "Compare the library with a card and list what to add or update",
        &["switch-sd-mgr library-plan --image card:SWITCHTEST --keys prod.keys"],
    ),
    e(
        "install-plan",
        "Plan installing game packages onto a card (nothing is written)",
        &["switch-sd-mgr install-plan --image card:SWITCHTEST --keys prod.keys --package Game.nsp"],
    ),
    e(
        "uninstall-plan",
        "Plan removing a game, update or extra content (nothing is written)",
        &[
            "switch-sd-mgr uninstall-plan --image card:SWITCHTEST --keys prod.keys --title 0100000000001000",
        ],
    ),
    e(
        "install",
        "Install packages into an emuMMC image file, or build a delta for a card",
        &[
            "switch-sd-mgr install --image card:SWITCHTEST --keys prod.keys --package Game.nsp --apply --yes --delta-out game.delta",
            "switch-sd-mgr install --image emummc-copy.img --keys prod.keys --package Game.nsp",
        ],
    ),
    e(
        "uninstall",
        "Remove a game from an emuMMC image file, or build a delta for a card",
        &[
            "switch-sd-mgr uninstall --image card:SWITCHTEST --keys prod.keys --title 0100000000001000 --apply --yes --unverified-ok --delta-out remove.delta",
        ],
    ),
    e(
        "delta-info",
        "Summarise a delta file: the card, the ranges and what applying changes",
        &["switch-sd-mgr delta-info game.delta"],
    ),
    e(
        "delta-verify",
        "Check a delta against a card or image, read-only",
        &["switch-sd-mgr delta-verify game.delta --image card:SWITCHTEST"],
    ),
    e(
        "lab-capture",
        "Take a read-only snapshot of a test card for a hardware lab",
        &["switch-sd-mgr lab-capture --image card:SWITCHTEST --keys prod.keys --out lab-before"],
    ),
    e(
        "lab-diff",
        "Compare two lab snapshots in plain words",
        &[
            "switch-sd-mgr lab-diff --before lab-before --after lab-after",
            "switch-sd-mgr lab-diff --before lab-before --after lab-after --json",
        ],
    ),
    e(
        "lab-files-capture",
        "List every file of a test card or folder with its hash into a manifest (read-only)",
        &[
            "switch-sd-mgr lab-files-capture --card card:SWITCHTEST --out lab-before.json",
            "switch-sd-mgr lab-files-capture --dir lab-card --out lab-before.json --include-nintendo",
        ],
    ),
    e(
        "lab-files-diff",
        "Compare two file manifests: added, removed and changed files (exit 1 when different)",
        &[
            "switch-sd-mgr lab-files-diff lab-before.json lab-after.json",
            "switch-sd-mgr lab-files-diff lab-before.json lab-after.json --json",
        ],
    ),
    e(
        "lab-fake-card",
        "Write a generated lab card for the fake-source scenarios",
        &[
            "switch-sd-mgr lab-fake-card --out lab-card",
            "switch-sd-mgr lab-fake-card --out lab-card --behind",
        ],
    ),
    e(
        "lab-fixture-older",
        "Install an app on a test card as an older build, so the next plan says update",
        &[
            "switch-sd-mgr lab-fixture-older --card card:SWITCHTEST --item tegraexplorer --yes",
            "switch-sd-mgr lab-fixture-older --dir lab-card --item labpad",
        ],
    ),
    e(
        "lab-fixture-modified",
        "Change one byte of an installed app's file, so the engine must keep it",
        &[
            "switch-sd-mgr lab-fixture-modified --card card:SWITCHTEST --item tegraexplorer --yes",
            "switch-sd-mgr lab-fixture-modified --dir lab-card --item labpad",
        ],
    ),
    e(
        "lab-fixture-clean",
        "Put back everything the lab made and check the card equals its baseline",
        &[
            "switch-sd-mgr lab-fixture-clean --card card:SWITCHTEST --yes",
            "switch-sd-mgr lab-fixture-clean --dir lab-card",
        ],
    ),
    e(
        "lab-run",
        "Run a whole hardware lab as a scenario with every step checked",
        &[
            "switch-sd-mgr lab-run all --dir lab-cards --fake-sources",
            "switch-sd-mgr lab-run care-install --dir lab-card --report lab-report.json",
            "switch-sd-mgr lab-run care-replace --target card:SWITCHTEST --real --yes --item tegraexplorer",
            "switch-sd-mgr lab-run care-firmware --target card:SWITCHTEST --real --yes",
        ],
    ),
    e(
        "installed-titles",
        "List the games installed on a card, marking archived ones (read-only)",
        &["switch-sd-mgr installed-titles --image card:SWITCHTEST --keys prod.keys"],
    ),
    e(
        "title-info",
        "Show names, versions, icons and sizes of installed games or packages",
        &[
            "switch-sd-mgr title-info --image card:SWITCHTEST --keys prod.keys",
            "switch-sd-mgr title-info --keys prod.keys --package Game.nsp",
        ],
    ),
    e(
        "nsp-export",
        "Save an installed game as NSP files (read-only on the card)",
        &[
            "switch-sd-mgr nsp-export --image card:SWITCHTEST --keys prod.keys --app 0100000000001000 --out exported",
        ],
    ),
    e(
        "sd-ls",
        "List the saves and content on the memory-card side of a card",
        &["switch-sd-mgr --sd /media/me/SWITCH_SD sd-ls --image card:SWITCHTEST --keys prod.keys"],
    ),
    e(
        "games",
        "Manage the games on a card: plan, build, apply, finish (same as the MCP tools)",
        &[
            "switch-sd-mgr games --help",
            "switch-sd-mgr games installed-titles --image card:SWITCHTEST",
            "switch-sd-mgr games check --image card:SWITCHTEST",
            "switch-sd-mgr games check --image card:SWITCHTEST --only 0100000000001000 --keys prod.keys",
            "switch-sd-mgr games emummc-games --image card:SWITCHTEST",
            "switch-sd-mgr games names-db-status",
            "switch-sd-mgr games names-db-update",
            "switch-sd-mgr games names-db-update --auto",
            "switch-sd-mgr games names-db-settings --keep-up-to-date on --fetch-pictures off",
            "switch-sd-mgr games names-db-pictures --title-ids 01008f6008c5e000",
            "switch-sd-mgr games storage-status",
            "switch-sd-mgr games storage-plan --item downloads --older-than-days 30",
            "switch-sd-mgr games storage-free --item downloads --older-than-days 30 --confirm <plan_hash from storage-plan>",
            "switch-sd-mgr games storage-plan --item undo_files --keep 5",
            "switch-sd-mgr games storage-settings --auto-free off --downloads-days 30 --keep-per-card 5",
            "switch-sd-mgr games setup-status",
            "switch-sd-mgr games care-status --card card:SWITCHTEST --refresh",
            "switch-sd-mgr games catalog-list --query ultra --limit 20",
            "switch-sd-mgr games care-plan --card card:SWITCHTEST --refresh",
            "switch-sd-mgr games care-plan --card card:SWITCHTEST --only hekate --themes always",
            "switch-sd-mgr games care-plan --card card:SWITCHTEST --only atmosphere --only hekate --leave-alone checkpoint",
            "switch-sd-mgr games care-plan --card card:SWITCHTEST --only mission_control --replace mission_control",
            "switch-sd-mgr games care-plan --card card:SWITCHTEST --remove sys_ftpd --remove ftpd_legacy",
            "switch-sd-mgr games care-plan --card card:SWITCHTEST --tidy static_patches --tidy empty_folders",
            "switch-sd-mgr games care-leave-alone --card card:SWITCHTEST --item checkpoint --dry-run",
            "switch-sd-mgr games care-leave-alone --card card:SWITCHTEST --item checkpoint --stop",
            "switch-sd-mgr games firmware-latest --refresh",
            "switch-sd-mgr games firmware-fetch --confirm 23.5.0 --card card:SWITCHTEST",
            "switch-sd-mgr games firmware-place --card card:SWITCHTEST --plan-only",
            "switch-sd-mgr games firmware-place --card card:SWITCHTEST",
            "switch-sd-mgr games firmware-place --card card:SWITCHTEST --force",
            "switch-sd-mgr games emummc-firmware --card card:SWITCHTEST --plan-only",
            "switch-sd-mgr games emummc-firmware --card card:SWITCHTEST --confirm 23.5.0",
            "switch-sd-mgr games emummc-backups --card card:SWITCHTEST",
            "switch-sd-mgr games emummc-restore --card card:SWITCHTEST --image ~/switch-sd-backups/emummc-backup.img --plan-only",
            "switch-sd-mgr games emummc-restore --card card:SWITCHTEST --image ~/switch-sd-backups/emummc-backup.img --confirm <plan_hash>",
            "switch-sd-mgr games emummc-restore --card card:SWITCHTEST --image ~/switch-sd-backups/emummc-backup.img --confirm <plan_hash> --confirm-name SWITCHTEST --acknowledge-replace",
            "switch-sd-mgr games emummc-backup-plan --card card:SWITCHTEST",
            "switch-sd-mgr games emummc-backup --card card:SWITCHTEST --confirm <plan_hash>",
            "switch-sd-mgr games emummc-backup-verify --image ~/switch-sd-backups/emummc-backup.img",
            "switch-sd-mgr games emummc-backup-record --image ~/switch-sd-backups/emummc-backup.img",
            "switch-sd-mgr games emummc-restore --card emuMMC-copy/eMMC/00 --image ~/switch-sd-backups/emummc-backup.img --plan-only",
            "switch-sd-mgr games care-plan --card card:SWITCHTEST --only system_software --refresh",
            "switch-sd-mgr games care-build --card card:SWITCHTEST --confirm <plan_hash>",
            "switch-sd-mgr games care-apply --card card:SWITCHTEST --confirm <plan_hash>",
            "switch-sd-mgr games care-verify --card card:SWITCHTEST",
            "switch-sd-mgr games care-runs --card card:SWITCHTEST",
            "switch-sd-mgr games care-undo --card card:SWITCHTEST --confirm <undo_id>",
            "switch-sd-mgr games boot-menu-status --card card:SWITCHTEST",
            "switch-sd-mgr games boot-menu-plan --card card:SWITCHTEST --action add --template sysnand",
            "switch-sd-mgr games boot-menu-plan --card card:SWITCHTEST --action rename --entry \"bootloader/hekate_ipl.ini#0#CFW - SysNAND\" --name \"Update my console\"",
            "switch-sd-mgr games boot-menu-plan --card card:SWITCHTEST --action wait --seconds 4",
            "switch-sd-mgr games boot-menu-apply --card card:SWITCHTEST --confirm <plan_hash>",
            "switch-sd-mgr games boot-menu-undo --card card:SWITCHTEST --confirm <undo_id>",
            "switch-sd-mgr games own-files-status --card card:SWITCHTEST",
            "switch-sd-mgr games own-files-plan --card card:SWITCHTEST",
            "switch-sd-mgr games own-files-plan --card card:SWITCHTEST --folder ~/my-switch-files --replace-different",
            "switch-sd-mgr games own-files-apply --card card:SWITCHTEST --confirm <plan_hash>",
            "switch-sd-mgr games own-files-undo --card card:SWITCHTEST --confirm <undo_id>",
            "switch-sd-mgr games own-files-save-plan --card card:SWITCHTEST",
            "switch-sd-mgr games own-files-save --card card:SWITCHTEST --confirm <plan_hash>",
            "switch-sd-mgr games icon-get --kind nro --card card:SWITCHTEST --path switch/Checkpoint/Checkpoint.nro",
            "switch-sd-mgr games library-folders",
            "switch-sd-mgr games library-folder-contents --folder Games --filter updates --sort size",
            "switch-sd-mgr games library-folder-open --folder Games",
            "switch-sd-mgr games library-folder-rename --folder Games --new-label ServerGames",
            "switch-sd-mgr games library-scan --folder Games",
            "switch-sd-mgr games library-list --group letter --filters damaged",
            "switch-sd-mgr games library-game --application-id 0100000000001000",
            "switch-sd-mgr games library-select --application-ids 0100000000001000 --card card:SWITCHTEST",
        ],
    ),
    e(
        "clone-plan",
        "Plan cloning a card to a new SD card: what is on it, what to keep, what fits where (read-only)",
        &[
            "switch-sd-mgr clone-plan --source card:SWITCHTEST --to-size 128000000000",
            "switch-sd-mgr clone-plan --source card:SWITCHTEST --to card:NEWCARD --layout A --keep emummc,settings --skip-folder roms",
        ],
    ),
    e(
        "self-update",
        "Look for a newer version of this program and install it",
        &[
            "switch-sd-mgr self-update --check",
            "switch-sd-mgr self-update --yes",
        ],
    ),
    e(
        "mcp",
        "Run the MCP server for AI agents on standard input and output",
        &[
            "switch-sd-mgr mcp --allow-root /media/me/SWITCHTEST",
            "switch-sd-mgr mcp --allow-write --allow-root /media/me/SWITCHTEST --keys prod.keys",
        ],
    ),
    e(
        "catalog-audit",
        "Rate the health of the update sources (network needed)",
        &[
            "switch-sd-mgr catalog-audit",
            "switch-sd-mgr catalog-audit --only atmosphere,hekate --out audit.json",
        ],
    ),
    e(
        "card-health",
        "Check a card for missing, damaged or leftover game files",
        &[
            "switch-sd-mgr card-health --image card:SWITCHTEST --keys prod.keys",
            "switch-sd-mgr card-health --image card:SWITCHTEST --keys prod.keys --fix --delta-out cleanup.delta",
        ],
    ),
    e(
        "move-plan",
        "Plan moving a game between console storage and the memory card",
        &[
            "switch-sd-mgr move-plan --image card:SWITCHTEST --keys prod.keys --title 0100000000001000 --to sd",
        ],
    ),
    e(
        "move",
        "Move a game between console storage and the memory card",
        &[
            "switch-sd-mgr move --image card:SWITCHTEST --keys prod.keys --title 0100000000001000 --to sd",
            "switch-sd-mgr move --image card:SWITCHTEST --keys prod.keys --title 0100000000001000 --to nand --apply --yes --delta-out move.delta --sd-root /media/me/SWITCHTEST",
        ],
    ),
    e(
        "move-repair",
        "Finish or undo a game move that was left half done",
        &[
            "switch-sd-mgr move-repair --image card:SWITCHTEST --keys prod.keys --title 0100000000001000 --choice keep-on-console",
        ],
    ),
    e(
        "queue-add",
        "Add games to install or remove to the work queue",
        &[
            "switch-sd-mgr queue-add --image card:SWITCHTEST --keys prod.keys --package Game.nsp",
            "switch-sd-mgr queue-add --image card:SWITCHTEST --keys prod.keys --uninstall 0100000000001000",
        ],
    ),
    e(
        "queue-list",
        "List the work queue in plain words",
        &["switch-sd-mgr queue-list"],
    ),
    e(
        "queue-run",
        "Prepare every waiting queue step and stop at ready to apply",
        &[
            "switch-sd-mgr queue-run --dry-run",
            "switch-sd-mgr queue-run --apply --yes",
        ],
    ),
    e(
        "queue-clear",
        "Remove finished entries from the work queue",
        &[
            "switch-sd-mgr queue-clear",
            "switch-sd-mgr queue-clear --all",
        ],
    ),
    e(
        "nand-snapshot-diff",
        "Compare two nand-snapshot folders",
        &["switch-sd-mgr nand-snapshot-diff --before snapshot-before --after snapshot-after"],
    ),
    e(
        "nand-map-diff",
        "Compare two nand-file-map files",
        &["switch-sd-mgr nand-map-diff --before before.json --after after.json"],
    ),
    e(
        "cards",
        "List the USB cards attached now, by label and role",
        &["switch-sd-mgr cards", "switch-sd-mgr cards --json"],
    ),
    e(
        "delta-apply",
        "Write a delta to a card (the only command that writes a card)",
        &[
            "switch-sd-mgr delta-apply game.delta --dry-run",
            "switch-sd-mgr delta-apply game.delta",
            "switch-sd-mgr delta-apply restore.delta --test-image emuMMC-copy/eMMC/00 --yes",
        ],
    ),
    e(
        "delta-undo",
        "Put a card back from the undo file a delta-apply saved",
        &[
            "switch-sd-mgr delta-undo ~/switch-sd-backups/deltas/undo-20260101-120000-game.delta --card SWITCHTEST",
        ],
    ),
    e(
        "elevated-apply",
        "Internal: the administrator half of delta-apply",
        &["switch-sd-mgr delta-apply game.delta"],
    ),
    e(
        "device-hash",
        "SHA-256 of a range of a file or device (read-only)",
        &[
            "switch-sd-mgr device-hash emummc.img",
            "switch-sd-mgr device-hash /dev/disk/by-label/SWITCHTEST 1048576 --start 0",
        ],
    ),
    e(
        "overlay-check",
        "Check overlays and homebrew for the marker Ultrahand needs",
        &["switch-sd-mgr overlay-check /media/me/SWITCH_SD/switch/.overlays"],
    ),
    e(
        "nand-extract",
        "Copy files out of the SYSTEM or USER partition (read-only)",
        &[
            "switch-sd-mgr nand-extract --image card:SWITCHTEST --keys prod.keys --path /save/8000000000000120 --out extracted",
        ],
    ),
    e(
        "nand-diff",
        "Compare two emuMMC images (partitions and SYSTEM files)",
        &[
            "switch-sd-mgr nand-diff --before before.img --after after.img --keys prod.keys --files-only",
        ],
    ),
    e(
        "backup",
        "Make and verify backups of the card's folders",
        &[
            "switch-sd-mgr backup create --dry-run",
            "switch-sd-mgr backup verify ~/switch-sd-backups/backup-20260101",
        ],
    ),
    e(
        "backup create",
        "Copy the card's folders to a new folder and verify the copy",
        &[
            "switch-sd-mgr backup create",
            "switch-sd-mgr backup create --out ~/switch-sd-backups/my-backup --dry-run",
        ],
    ),
    e(
        "backup verify",
        "Check a backup again against its manifest",
        &["switch-sd-mgr backup verify ~/switch-sd-backups/backup-20260101"],
    ),
    e(
        "contents",
        "Inspect the card's atmosphere/contents folders",
        &[
            "switch-sd-mgr contents list",
            "switch-sd-mgr contents audit",
        ],
    ),
    e(
        "contents list",
        "List every title folder without changing anything",
        &["switch-sd-mgr contents list"],
    ),
    e(
        "contents audit",
        "Rate each sysmodule against the catalog and the firmware",
        &[
            "switch-sd-mgr contents audit",
            "switch-sd-mgr contents audit --target 21.0.0",
        ],
    ),
    e(
        "contents quarantine",
        "Switch entries off without deleting them",
        &[
            "switch-sd-mgr contents quarantine 0100000000000a0b --yes",
            "switch-sd-mgr contents quarantine --recommended --yes",
        ],
    ),
    e(
        "contents restore",
        "Switch quarantined entries back on",
        &[
            "switch-sd-mgr contents restore 0100000000000a0b --yes",
            "switch-sd-mgr contents restore --all --yes",
        ],
    ),
    e(
        "firmware",
        "Firmware catalog, comparison and verified download",
        &[
            "switch-sd-mgr firmware list",
            "switch-sd-mgr firmware check",
        ],
    ),
    e(
        "firmware list",
        "List stable firmware releases from the catalog",
        &[
            "switch-sd-mgr firmware list",
            "switch-sd-mgr firmware list --limit 3",
        ],
    ),
    e(
        "firmware check",
        "Compare the installed firmware with the catalog",
        &[
            "switch-sd-mgr firmware check",
            "switch-sd-mgr firmware check --installed 20.1.0",
        ],
    ),
    e(
        "firmware inspect",
        "Read the version of an unpacked firmware folder",
        &["switch-sd-mgr firmware inspect --dir SD/firmware --keys prod.keys"],
    ),
    e(
        "plan",
        "Show what an install would do, downloading into the temp folder only",
        &["switch-sd-mgr plan atmosphere"],
    ),
    e(
        "preflight",
        "Check a memory card before setting it up (read-only)",
        &[
            "switch-sd-mgr preflight",
            "switch-sd-mgr preflight --path /media/me/SWITCH_SD",
        ],
    ),
    e(
        "list",
        "List the packages installed on the card with their versions",
        &["switch-sd-mgr list", "switch-sd-mgr list --json"],
    ),
    e(
        "sync",
        "Copy Custom_stuff onto the SD folder (a card, with Undo: games own-files-plan)",
        &["switch-sd-mgr sync"],
    ),
    e(
        "helper-install",
        "One-time setup of the passwordless card write on Linux (run with sudo)",
        &[
            "sudo switch-sd-mgr helper-install",
            "sudo switch-sd-mgr helper-install --user me --no-udev-rule",
        ],
    ),
    e(
        "helper-uninstall",
        "Remove the passwordless card write again (run with sudo)",
        &["sudo switch-sd-mgr helper-uninstall"],
    ),
    e(
        "helper-status",
        "Show how a card write will be authorised and whether the installed helper is current",
        &[
            "switch-sd-mgr helper-status",
            "switch-sd-mgr helper-status --json",
        ],
    ),
    e(
        "helper-protocol",
        "Print this copy's card helper protocol number and entry points (read-only)",
        &[
            "switch-sd-mgr helper-protocol",
            "switch-sd-mgr helper-protocol --json",
        ],
    ),
    e(
        "image-copy",
        "Make a working copy of an emuMMC image and prove it identical",
        &["switch-sd-mgr image-copy emummc.img emummc-work.img"],
    ),
    e(
        "image-verify",
        "Compare an emuMMC image with a card's emuMMC partition, byte for byte",
        &["switch-sd-mgr image-verify emummc.img --card SWITCHTEST"],
    ),
];

fn text_of(command: &Command) -> String {
    command
        .get_long_about()
        .or_else(|| command.get_about())
        .map(ToString::to_string)
        .unwrap_or_default()
}

fn decorate_one(command: Command, entry: &Entry) -> Command {
    let long = text_of(&command);
    let examples: String = entry
        .examples
        .iter()
        .map(|line| format!("  {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let heading = if entry.examples.len() == 1 {
        "Example"
    } else {
        "Examples"
    };
    let body = if long.trim().is_empty() {
        entry.about.to_string()
    } else {
        long.trim().to_string()
    };
    command
        .about(entry.about)
        .long_about(format!("{body}\n\n{heading}:\n{examples}"))
}

fn apply(command: Command, path: &[&str], entry: &Entry) -> Command {
    match path {
        [] => command,
        [name] => command.mut_subcommand(*name, |sub| decorate_one(sub, entry)),
        [head, rest @ ..] => command.mut_subcommand(*head, |sub| apply(sub, rest, entry)),
    }
}

/// Adds the one-line description and the examples of every table entry to the command tree.
pub fn decorate(mut root: Command) -> Command {
    for entry in TABLE {
        let path: Vec<&str> = entry.path.split(' ').collect();
        root = apply(root, &path, entry);
    }
    root
}
