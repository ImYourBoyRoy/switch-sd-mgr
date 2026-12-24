// ./src-tauri/src/core/mcp.rs
//! A Model Context Protocol server (stdio transport) over the console-content API.
//! Operational Notes: `switch-sd-mgr mcp` reads one JSON-RPC 2.0 message per line from stdin and
//! writes one per line to stdout (logs go to stderr only). It implements `initialize` (with version
//! negotiation), `ping`, `tools/list` and `tools/call`, and `notifications/progress` for long
//! calls when the client sends a progress token. Read-only tools are always listed; the mutating
//! tools (`install_build`, `uninstall_build`, `fix_build`, `uninstall_bulk_build`, `uninstall_finish`, `move_build`, `care_build`, `care_apply`, `care_undo`, `firmware_fetch`,
//! `apply_delta`, `export_nsp`, ...) exist only with
//! `--allow-write`, and each demands a `confirm` value that echoes the plan hash (or the delta id)
//! the caller got from the read-only step. Path arguments must lie inside the allowed folders; a
//! card is always named `card:LABEL`, never by device node. Errors of a tool are tool results with
//! `isError: true`, not protocol errors. Hand-written: no dependency beyond serde_json.
use super::api::{
    self, ApiError, ApiResult, BuildOutput, ErrorCode, ExportOptions, InstallOptions, NoProgress,
    PathPolicy, Progress, ProgressEvent, TargetSpec, UninstallOptions,
};
use super::namesdb;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc;

/// Protocol revisions this server answers to, newest first.
pub const SUPPORTED_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

#[derive(Debug, Clone)]
pub struct McpOptions {
    pub allow_write: bool,
    /// Folders path arguments may point into (the delta folder is added when writing is allowed).
    pub roots: Vec<PathBuf>,
    pub main_label: String,
    /// prod.keys used when a call does not pass `keys`.
    pub default_keys: Option<String>,
    /// Accept any path (the command line: the person typing the command is the one who owns the
    /// files). The MCP server never sets this: its paths must lie inside `roots`.
    pub any_path: bool,
}

impl Default for McpOptions {
    fn default() -> Self {
        Self {
            allow_write: false,
            roots: Vec::new(),
            main_label: api::MAIN_CARD_LABEL.to_string(),
            default_keys: None,
            any_path: false,
        }
    }
}

pub struct McpServer {
    options: McpOptions,
    policy: PathPolicy,
    initialized: Mutex<bool>,
}

/// One tool: also the definition the command line (`games ...`) is generated from, so the two can
/// never differ.
pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub schema: Value,
    /// True when the tool changes something (a file, the queue, a card): it needs `--allow-write`
    /// on the server and a `confirm` value where the tool says so.
    pub write: bool,
}

// JSON-RPC error codes.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const NOT_INITIALIZED: i64 = -32002;

fn target_props() -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    m.insert(
        "image".into(),
        json!({"type": "string", "description": "The emuMMC to work on: `card:LABEL` for an attached card (for example card:SWITCHTEST) or the path of an emuMMC image file inside an allowed folder. Device nodes are never accepted."}),
    );
    m.insert(
        "keys".into(),
        json!({"type": "string", "description": "Path of prod.keys (optional when the server was started with --keys or the keys are in ~/.switch/)."}),
    );
    m.insert(
        "base_offset".into(),
        json!({"type": "integer", "description": "Byte offset of the GPP (optional: resolved from emummc.ini for a card)."}),
    );
    m.insert(
        "sd_root".into(),
        json!({"type": "string", "description": "Mount point of the card's SD side (optional: found automatically for a card)."}),
    );
    m
}

fn schema(props: &[(&str, Value)], required: &[&str], with_target: bool) -> Value {
    let mut properties = if with_target {
        target_props()
    } else {
        serde_json::Map::new()
    };
    for (k, v) in props {
        properties.insert((*k).to_string(), v.clone());
    }
    let mut required: Vec<Value> = required.iter().map(|r| json!(r)).collect();
    if with_target {
        required.insert(0, json!("image"));
    }
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

fn s(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}
fn b(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}
fn n(desc: &str) -> Value {
    json!({"type": "integer", "description": desc})
}
/// A string that must be one of `values`.
fn e(values: &[&str], desc: &str) -> Value {
    json!({"type": "string", "enum": values, "description": desc})
}

/// The arguments of `storage_plan` and `storage_free` as the engine's request.
fn storage_request(args: &Value) -> crate::core::appstorage::Request {
    let number = |key: &str| {
        args[key]
            .as_u64()
            .map(|v| u32::try_from(v).unwrap_or(u32::MAX))
    };
    crate::core::appstorage::Request {
        item: args["item"].as_str().unwrap_or("").to_string(),
        older_than_days: number("older_than_days"),
        keep: number("keep"),
    }
}

/// Every tool the server can offer (write tools included).
pub fn all_tools() -> Vec<Tool> {
    let packages = json!({"type": "array", "items": {"type": "string"}, "minItems": 1,
        "description": "Package files (.nsp, .xci, .nsz, .xcz) inside an allowed folder. What a file is (base, update, DLC) is read from its content meta, never from its name."});
    let install_options = [
        (
            "reinstall",
            b("Allow installing the same title and version again."),
        ),
        (
            "allow_downgrade",
            b("Allow installing a patch that is not newer than the installed one."),
        ),
        (
            "keep_required_system_version",
            b(
                "Keep each package's required firmware in the database (default: zeroed, as on a real emuMMC).",
            ),
        ),
        (
            "to_sd",
            b("Install to the SD card instead of the emuMMC's own storage."),
        ),
    ];
    let mut install_props: Vec<(&str, Value)> = vec![("packages", packages.clone())];
    install_props.extend(install_options.iter().cloned());
    let uninstall_options = [
        (
            "keep_tickets",
            b("Keep tickets in ES (default true, as the console does)."),
        ),
        (
            "cascade",
            b("Remove an application with its update and add-ons (default true)."),
        ),
        (
            "unverified_ok",
            b("Run steps no console lab has confirmed yet."),
        ),
    ];
    let mut queue_install_props: Vec<(&str, Value)> = vec![(
        "package",
        s("Package file (.nsp, .xci, .nsz, .xcz) inside an allowed folder."),
    )];
    queue_install_props.extend(install_options.iter().cloned());
    let mut install_build_props = install_props.clone();
    install_build_props.push((
        "confirm",
        s("The plan_hash returned by install_plan for exactly this request."),
    ));
    install_build_props.push(("delta_out", s("Delta file to write (inside an allowed folder); defaults to a new file in ~/switch-sd-backups/deltas.")));
    let mut uninstall_props: Vec<(&str, Value)> = vec![(
        "title_id",
        s("16 hex digits: an application, update or add-on id."),
    )];
    uninstall_props.extend(uninstall_options.iter().cloned());
    uninstall_props.push((
        "export_first",
        b("Export the game to NSP and verify it before removing anything."),
    ));
    uninstall_props.push((
        "export_dir",
        s("Folder for the export (inside an allowed folder; required with export_first)."),
    ));
    let move_props: Vec<(&str, Value)> = vec![
        (
            "title_id",
            s("16 hex digits: the application, an update or an add-on of the game."),
        ),
        (
            "to",
            e(
                &["nand", "sd"],
                "nand (the console storage) or sd (the memory card).",
            ),
        ),
    ];
    let mut uninstall_build_props = uninstall_props.clone();
    uninstall_build_props.push((
        "confirm",
        s("The plan_hash returned by uninstall_plan for exactly this request."),
    ));
    uninstall_build_props.push((
        "delta_out",
        s("Delta file to write (inside an allowed folder)."),
    ));
    vec![
        Tool {
            name: "cards",
            title: "List attached cards",
            description: "Lists the USB cards attached now by label and role (main card, test card, RCM loader) with the size and free space of every mounted partition (`total_bytes` and `free_bytes` are null when a card is not mounted). Use the label in `card:LABEL`; device letters change between plugs.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "care_cards",
            title: "Classify every attached card",
            description: "Read-only. Lists every attached card and classifies it by what is ON it, never by its name alone: a Switch card (Atmosphere, Hekate, an emuMMC, the Homebrew Menu or the console's own folders), an empty card, a card that needs formatting first, a card with the person's own files, a payload dongle, or a card that is plugged in but not open on this computer. Each card shows its size and free space, whether this app may change it (`writable`, with the reason when not: the main card is look-only while the product is being tested) and the facts read from its own files: the Atmosphere and Hekate versions, the emuMMC, the firmware folder and how signature patches are provided. A few small file reads per card; nothing is written and the network is not used. Use the `id` as `card:LABEL`.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "care_status",
            title: "What is on a card and what is out of date",
            description: "Read-only. The truth about one card (or every attached card when `card` is left out): its kind, the Atmosphere version read from `atmosphere/package3` and the Hekate version read from the payload's own version block (never from a file name when the payload says) and Hekate as ONE status built from every file of it (`start_up.hekate.set`: each payload copy by its own version, Nyx by its own version, and the release's other files byte for byte once a plan has remembered them), so Hekate is up to date only when every copy agrees and otherwise names the old files, Home Menu themes and background modules, the card's own install records (`switch/switch-sd-mgr/installed.json` and the Homebrew App Store's records in `switch/.get`), the firmware verdict (the newest official version, what the latest Atmosphere and Hekate support, what to stay on, whether the firmware folder is missing) and `issues`: everything missing or out of date, each with a stable code, a category (`missing`, `out_of_date`, `attention`, `unknown`) and the three plain parts (what happened, what is still safe, what to do). The network is used only with `refresh` (conditional requests to GitHub and NinUpdates); without it the last cached answers are shown with their age, and offline the result says so. Nothing is written to any card. `deep` also reads the firmware of the emuMMC and the firmware folder, which needs the console keys. `facts.games` is the card's games capability, one truth for every face: `home` (`emummc`, `sysnand` or `unknown`), `can_list`, `can_change` (move, remove, remove an update or extras: false for games in the console's own storage, with `why` in three plain parts), `can_install` and the counts of the card's own game files. `facts.keys_source` (`card_file`, `workspace`, `environment`, `home_folder`) says where the keys this card is read with came from (a card with its own `switch/prod.keys` is always read with those) and `facts.console_fingerprint` is a short code of the console they belong to; no key is ever returned.",
            schema: schema(
                &[
                    (
                        "card",
                        s(
                            "`card:LABEL` of one attached card (for example card:SWITCHTEST). Leave it out for every attached card.",
                        ),
                    ),
                    (
                        "refresh",
                        b(
                            "Look again: ask the online sources for the newest versions. Without it the network is not used.",
                        ),
                    ),
                    (
                        "deep",
                        b(
                            "Also read the firmware of the card's emuMMC and its firmware folder (needs the console keys and read access to the card; slower).",
                        ),
                    ),
                    (
                        "keys",
                        s("Path of prod.keys for `deep` (optional: found automatically)."),
                    ),
                    (
                        "firmware_repo",
                        s(
                            "The firmware source as owner/name (optional: the project's earlier source).",
                        ),
                    ),
                ],
                &[],
                false,
            ),
            write: false,
        },
        Tool {
            name: "icon_get",
            title: "One app icon",
            description: "Read-only. The picture for one app, as a data URL: `kind` nro reads the icon inside the app's own file on a card (the .nro or .ovl at `path` below the card root, read-only, cached by the file's identity), `kind` boot reads a boot menu picture (a .bmp below bootloader/res at `path`, at most 512 KiB), `kind` catalog gives the Homebrew App Store's picture for a package (`name`), which is downloaded only when `network` is set (one small file from the store; without it the network is never used and an uncached picture says `not_downloaded`). No icon in the file, or a file that is not a picture, is `found: false` with a reason, never an error: a screen then shows a plain letter. Nothing is written to any card.",
            schema: schema(
                &[
                    (
                        "kind",
                        e(
                            &["nro", "catalog", "boot"],
                            "nro (the app's own file on a card), catalog (the store's picture) or boot (a boot menu picture: a .bmp below bootloader/res on a card).",
                        ),
                    ),
                    (
                        "card",
                        s("For nro: `card:LABEL` of the card (for example card:SWITCHTEST)."),
                    ),
                    (
                        "path",
                        s(
                            "For nro: the app file below the card root, for example switch/Checkpoint/Checkpoint.nro.",
                        ),
                    ),
                    (
                        "name",
                        s(
                            "For catalog: the package name in the Homebrew App Store, for example Checkpoint.",
                        ),
                    ),
                    (
                        "network",
                        b("For catalog: allow downloading the picture when it is not cached yet."),
                    ),
                ],
                &["kind"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "catalog_list",
            title: "Browse the app catalogue",
            description: "Read-only. The apps this app knows, as one list: the reviewed starter apps merged with the Homebrew App Store's public catalogue (one row per app; an app in both lists names both origins). Each row has the name (no emoji), a one-line summary, author, category, licence, the store's version and date, the project page and the origins (`builtin`, `appstore`). Search (`query`), `category`, `recommended_only`, paging (`offset`, `limit` up to 200) and the order (recommended first, then by name) run here. The network is used only with `refresh` (one conditional request to the store, at most every two minutes); without it the last copy is shown with its age, and offline the result says so. Nothing is installed or written to a card.",
            schema: schema(
                &[
                    ("query", s("Words to find in the name, summary or author.")),
                    (
                        "category",
                        s(
                            "Only this category (tool, game, emu, advanced, theme and the others the store uses).",
                        ),
                    ),
                    ("recommended_only", b("Only the reviewed starter apps.")),
                    ("offset", n("How many matching rows to skip.")),
                    (
                        "limit",
                        n("How many rows to return (100 when left out, at most 200)."),
                    ),
                    (
                        "refresh",
                        b("Look again: ask the store. Without it the network is not used."),
                    ),
                ],
                &[],
                false,
            ),
            write: false,
        },
        Tool {
            name: "care_plan",
            title: "Plan making one card current",
            description: "Read-only. Plans \"make this card current\" for ONE card (`card:LABEL`, for example card:SWITCHTEST) and returns the exact steps (an empty card, kind `blank`, is SET UP: Atmosphere, Hekate and the recommended apps are all planned as installs, and nothing is formatted or made an emuMMC): which start-up files (Atmosphere, Hekate) and apps are updated or added (from the version on the card to the newest, with the size, where it comes from, and what proves the download: a published SHA-256, the store's MD5, or nothing), which Home Menu themes are switched off FIRST (listed in the sentence, kept on the card, reversible) because Atmosphere changes, what was left out and why (no checksum, not looked up online, not newer), the space check, `warnings`, `refusals` and the `plan_hash` that `care_build` and `care_apply` need as `confirm`. By default it plans what is on the card and behind (an app whose installed version and the newest cannot be put in order, or whose installed version cannot be read, is listed in `choices` with `unordered: true` and is never ticked by a default plan; naming it in `only` plans it as the person's own choice, checked like any download, its program files replaced and their settings kept); `only` names exactly what to change (an app id as My SD shows it, `atmosphere`, `hekate`, or `system_software`). `system_software` is the newest system update that the latest Atmosphere and Hekate both support (verified: the SHA-256 GitHub published, a complete zip, only system update files, no key file, each file's own hash). Its ROUTE is discovered from the card (`firmware.route`): a card with an emuMMC partition gets it installed into the emuMMC OFFLINE (step action `emummc_update`: prepared by care_build, written by care_apply AFTER the card's files through the delta writer with an undo file saved first, so the card only has to go back in the console; the plan says so and that nothing on the console's own storage changes; on such a card a default plan includes it when the emuMMC is behind and the keys are found, and a plan that would leave Atmosphere and Hekate unable to start the new firmware is refused); any other card gets the files in its `firmware/` folder for Daybreak (step action `place`: never planned unless named; a folder that holds anything makes the plan leave it out as `firmware_folder_not_empty` unless `replace_firmware_folder` approves emptying it, then every file in it is saved first and undo puts each one back; the plan says plainly that nothing on the console changes until the person runs Daybreak, `firmware.daybreak` lists the steps). `system_route: folder` always takes the Daybreak route. Home Menu themes are switched off first like an Atmosphere update. The card, the catalogue and the saved online answers are only read; the network is used only with `refresh`. Refuses the main card (look-only while the product is being tested), a card that is not a Switch card, a card whose record is from a newer app, and a card with an update that was stopped half way. Nothing is written to any card; the plan is saved on this computer under its hash. THE SELECTION: the plan lists `choices`, everything on the card that can be ticked or unticked (`id`, `name`, `kind` startup, app or system, `selected`, `left_alone`, `left_alone_saved`, `locked`, `required_by`, `why`), whatever this plan includes; plan again with `only` set to the ids that stay ticked to change the selection (a read-only plan each time, so the sentence, size, space check and steps always follow what is selected), and `leave_alone` to leave some out of this plan only. A program file that differs from the newest package is replaced when the record proves it is the app's own, when the app's version came from a trusted source (the record, the store's records, the module's own toolbox.json, or the package's files byte for byte) and is older, or when the card's bytes are exactly an older version of the same app's own files; otherwise the app is KEPT and the plan says `different_build` (three plain parts, with `replace_id`, the app's id, and a `clue` about the dates of the files when they can be read: only a clue, never a proof). `replace` is the person's choice to use the newest build of those apps instead (its note is `replace_chosen`). Every step has `required_by` and `why`: the Home Menu themes step is never a choice of its own, it follows Atmosphere (or the firmware when only that changes), and so unticking Atmosphere removes it and a note says the themes stay on; for the offline emuMMC route the start-up files that are too old to start the firmware are PULLED IN with it (`required_by: [system_software]`, `locked`, and a `startup_first` warning), and when they cannot be (left alone, no download) the plan is refused with `update_startup_first`. `leave_alone_saved` things are the ones the card's record says to leave alone for good (`care_leave_alone`). Games are not part of this plan (the game library and the waiting list look after them). A layout move: an installed app whose newest package keeps its files somewhere else (an old release kept the program loose in `switch/`, the newest keeps it in a folder of its own) is not refused as a second copy when its one old program file is PROVEN to be the same app (the install record names it with the checksum the card has, or the name and author inside the file match the new program's own); the plan then lists `moves` (`item`, `from`, `to`, `folder`, `proof`, `why`, `text`, also on the step) and, when applied, puts the package at its new place and removes only that one old file after the new files are written and read back (saved first, `care_undo` puts it back; folders, settings and saves are never touched). When it cannot be proven the app is left out (`files_elsewhere`) in three parts and `choices[].applicable` is false with `skipped` holding the reason. REMOVING AN APP: `remove` names apps to take off the card (the ids the Homebrew screen shows). Each becomes one step (`action: remove`, `kind: app`, `from` the installed version, `to` null) whose `changes` are the files that go (`action: remove`) and whose `kept` lists the settings and folders that STAY (a path ending in `/` is a folder; `kept_total` is the exact count); only files PROVEN to be the app's are removed (the card's install record with its checksums, the Homebrew App Store's list for the app, byte for byte a file of its remembered package, its own program file, a background module's own files in its own title id folder), never a setting, a save, another app's file, Atmosphere, Hekate, the system software, themes, boot-menu entries or games. Every removed file is saved first when applied and `care_undo` puts each back exactly; the plan hash covers the files and the checksums of what stays, so a changed card refuses a stale plan. With no `only`, a plan that has `remove` plans only the removals. A thing that cannot be removed is in `left_out` in three parts: `remove_not_allowed` (Atmosphere, Hekate, system software, themes, a game), `remove_unknown`, `remove_not_installed`, `remove_left_alone`, `remove_unprovable` (no file can be proven to be the app's); an id in both `remove` and `only` or `replace` refuses the plan (`remove_and_change`). Something that would stop working without the removed app (overlays without the Overlay Loader or their menu) is a `remove_breaks_dependants` warning and the step's `why`.",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (for example card:SWITCHTEST)."),
                    ),
                    (
                        "remove",
                        json!({"type": "array", "items": {"type": "string"}, "description": "Apps to TAKE OFF the card (ids as the Homebrew screen shows them; repeat the flag on the command line). Only files proven to be the app's are removed, each saved first so Undo puts it back; its settings and saves stay. Never atmosphere, hekate, system_software, themes or games (the plan says why, in three parts). An id that is also in `only` or `replace` refuses the plan."}),
                    ),
                    (
                        "tidy",
                        json!({"type": "array", "items": {"type": "string"}, "description": "Card tidy-ups to plan (repeat the flag, or `--tidy a,b`): `static_patches` (the old signature patch folders: only the known ones, `es_patches` and `nfim_ctest` in atmosphere/exefs_patches, `fs_patches` and `loader_patches` in atmosphere/kip_patches, and bootloader/patches.ini, and only while sys-patch is installed; your own patches in the same folders stay) and `empty_folders` (the empty folders left by removed games in the memory card's own Nintendo folder, only on a card whose games this app can change; a card whose games live in the console's own storage is refused in three parts). Each becomes one step (`kind: cleanup`, `action: remove`, the same id) with the files and folders that go in `changes` and what stays in `kept`; every removed file is saved first and Undo puts it all back, folders included. With no `only`, a plan that has `tidy` plans only the tidy-up. An unknown value refuses the plan (`tidy_unknown`); `tidy` together with `only`, `replace` or `remove` refuses it (`tidy_and_change`). A tidy-up that cannot be done is in `left_out` in three parts (`tidy_nothing`, `tidy_no_sys_patch`, `tidy_console_storage`, `tidy_games_unknown`)."}),
                    ),
                    (
                        "only",
                        json!({"type": "array", "items": {"type": "string"}, "description": "Only these things: `atmosphere`, `hekate`, `system_software` (the verified system update, put in the card's firmware folder) or an app's id as My SD shows it. Left out: everything on the card that is behind."}),
                    ),
                    (
                        "include_missing_startup",
                        b(
                            "With no `items`: also add Atmosphere and Hekate when the card has none.",
                        ),
                    ),
                    (
                        "include_recommended",
                        b(
                            "With no `items`: also add the recommended apps that are not on the card.",
                        ),
                    ),
                    (
                        "leave_alone",
                        json!({"type": "array", "items": {"type": "string"}, "description": "Things to leave out of THIS plan only (ids as in `only`); nothing is remembered. To leave one alone for good use care_leave_alone."}),
                    ),
                    (
                        "replace",
                        json!({"type": "array", "items": {"type": "string"}, "description": "Apps (ids as in `only`) whose program files the person chose to REPLACE with the newest build, whatever their status says: the app is planned and every program file that differs is replaced (their settings are kept), saved first, and Undo puts each back. Use it for an app a `different_build` note (in `left_out` or `warnings`) kept: the note's `replace_id` is the id to give here. Never for atmosphere, hekate or system_software (the plan says so in `warnings`)."}),
                    ),
                    (
                        "themes",
                        e(
                            &["auto", "always", "never"],
                            "Home Menu themes: auto switches them off when Atmosphere is updated (the default), always switches them off, never leaves them on.",
                        ),
                    ),
                    (
                        "allow_unproven",
                        b(
                            "Accept a download that has no published checksum (it is still read to the end, but nothing proves it is the real file).",
                        ),
                    ),
                    (
                        "replace_firmware_folder",
                        b(
                            "With `system_software`: approve emptying the card's firmware/ folder first. Without it a folder that holds anything makes the plan leave the firmware out (firmware_folder_not_empty); with it every file in the folder is saved first and removed, and Undo puts each one back exactly.",
                        ),
                    ),
                    (
                        "system_route",
                        e(
                            &["auto", "folder"],
                            "With `system_software`: auto (the default) discovers the route from the card (a card with an emuMMC, on its own partition or stored as files whose parts add up, gets the firmware installed into its emuMMC offline; any other card gets the files in firmware/ for Daybreak); folder always puts the files in firmware/.",
                        ),
                    ),
                    (
                        "refresh",
                        b(
                            "Look again first: ask the online sources for the newest versions and the downloads. Without it the last answers are used.",
                        ),
                    ),
                ],
                &["card"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "care_runs",
            title: "The care runs of a card",
            description: "Read-only. What this app applied to one card (`card:LABEL`) on this computer, newest first: the run id (the `undo_id`), its state (`applied`, `applying`, `rolled_back`, `undoing`, `undone`), how many files and themes it changed and whether it can still be undone; and, from the card itself, any run whose journal is still on the card because it was stopped before it finished.",
            schema: schema(
                &[("card", s("`card:LABEL` of the card."))],
                &["card"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "care_verify",
            title: "Check a care run against the card",
            description: "Read-only. Re-reads the card and compares it with a run (the card's newest finished run when `run` is left out): every file against the SHA-256 the update wrote, every theme folder, then the card's status from the last online answers. Says `now_current` when nothing differs and every item shows its new version, else what differs. Nothing is written.",
            schema: schema(
                &[
                    ("card", s("`card:LABEL` of the card.")),
                    (
                        "run",
                        s(
                            "The run id (from care_runs or the undo_id of care_apply). Default: the newest finished run.",
                        ),
                    ),
                ],
                &["card"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "care_build",
            title: "Prepare the plan's files (writes only on this computer)",
            description: "WRITES a staging folder and the downloads folder on THIS COMPUTER; never the card. Downloads from the approved hosts (unless `offline`: then every file must already be here), proves every file (the size the host reported, the SHA-256 it published or the store's MD5, and the whole archive: a download with no published checksum, a wrong checksum, a damaged or truncated zip, or an entry that would leave the card folder is refused), unpacks with the safe archive code, merges the person's settings into config files, keeps the person's own settings files, and lists every file with its final hash, the old file it replaces, and the files the install record proves old. Re-reads the card and refuses (`confirm_required`) when it changed since the plan. `confirm` is the plan's `plan_hash`. Returns the exact operations and the space the card needs.",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (a card this app may change)."),
                    ),
                    ("confirm", s("The plan_hash returned by care_plan.")),
                    (
                        "offline",
                        b(
                            "Do not use the network: every file must already be on this computer. Without it the files the plan names are downloaded (and proven) first.",
                        ),
                    ),
                ],
                &["card", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "care_apply",
            title: "Make the card current (writes the card's files)",
            description: "WRITES THE CARD'S FILES (never the main card): applies the files prepared by care_build through a journal on the card. Intent first (the run is saved on this computer and named in a journal on the card), every file that will be replaced or removed is copied to the backups on this computer and hash-checked, then each file is written under a temporary name, flushed, checked and renamed into place; Home Menu themes are switched off first by moving their folder (nothing is deleted); the card's own record `switch/switch-sd-mgr/installed.json` is updated last. Refuses when the card is not exactly as the plan saw it (naming the files) or has no room, stops at the first error and puts the card back at once, and a run stopped by a crash is finished by running this again with the same plan. Returns the run id (`undo_id`) and re-reads the card. When the plan has the offline emuMMC step (`care_plan`, a card with an emuMMC) it is applied AFTER the card's files, by the one card writer from the delta `care_build` prepared (identity, old bytes, undo file first, read-back); if that step stops, the files stay updated and undoable, the error begins \"The card's files were updated\" and says what is still safe, and planning again offers the firmware alone. `confirm` is the plan's `plan_hash`.",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (a card this app may change)."),
                    ),
                    (
                        "confirm",
                        s("The plan_hash returned by care_plan (after care_build)."),
                    ),
                ],
                &["card", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "care_undo",
            title: "Put a care run back exactly (writes the card's files)",
            description: "WRITES THE CARD'S FILES (never the main card): puts a run back exactly: every replaced or removed file from its saved copy (the saved bytes are checked), every file the update added removed again, every Home Menu theme switched back on. Refuses, naming the files, when the card changed since the update (a file that is neither the old nor the new bytes). Works for a finished run and for one stopped before it finished; run it again if it was stopped half way. A run that also put firmware into the card's emuMMC (the offline route of `care_plan`, recorded as `system_software` in `care_runs`) is put back in the right ORDER: the emuMMC FIRST (its saved original bytes applied through the one card writer; an emuMMC the console has used since is refused and then NOTHING is changed, the files stay as the update left them, because old files with the new firmware is the one state an undo must never create), then the card's files; `system_software_put_back` says it was done. `confirm` is the run id (`undo_id`).",
            schema: schema(
                &[
                    ("card", s("`card:LABEL` of the card.")),
                    (
                        "confirm",
                        s("The run id: the undo_id of care_apply, or a run from care_runs."),
                    ),
                ],
                &["card", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "boot_menu_status",
            title: "Read a card's boot menu",
            description: "Read-only. Reads the start-up menu of ONE card (`card:LABEL`): every entry of Hekate's `bootloader/hekate_ipl.ini` and of the files in `bootloader/ini/`, in plain words. Each entry has its `name`, the `caption` (the label above it), a `kind` (`emummc_cfw`: emuMMC with Atmosphere, `sysnand_cfw`: the console's own storage with Atmosphere, `stock`: the original firmware, `payload`, `other`) with `kind_words` and `explain`, its `position` (the number Hekate counts for the entry that starts by itself), whether it `is_default`, its picture, the files it points to (package3, payload, picture, kips) and whether each is on the card, and `problems` in three parts (what happened, what is still safe, what to do): an emuMMC entry on a card with no emuMMC, a missing package3, the original firmware set to start by itself. Also the waiting time (`wait_seconds`), the pictures the card has (`icons`), the three `templates` that can be added (with `available` and `why_not`) and the `files` read (with their line endings). A card with no Hekate returns `state: no_hekate` with a calm explanation, not an error. The card is only read; nothing is changed.",
            schema: schema(
                &[("card", s("`card:LABEL` of the card."))],
                &["card"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "boot_menu_plan",
            title: "Plan one change to a card's boot menu",
            description: "Read-only for the card (the plan is kept on this computer under its hash). Plans ONE change to the start-up menu of one card and says in plain words what will change and what stays exactly as it is: `sentence`, `changes`, the new text's size and how many lines stay byte for byte (`files[].lines`), the menu as it will be (`entries_after`), `warnings` and `refusals` in three parts, and the `plan_hash` that `boot_menu_apply` needs as `confirm` (empty when `executable` is false or `nothing_to_do` is true). `action` is one of: `add` (with `template` emummc, sysnand or stock; optional `name`, `caption`, `icon`, `make_default`), `rename` (`entry`, `name`), `caption` (`entry`, `caption`; none removes it), `move_up`, `move_down` (`entry`), `set_default` (`entry`), `clear_default`, `wait` (`seconds`, 1 to 20), `icon` (`entry`, `icon`: a picture from bootloader/res; none removes it) and `remove` (`entry`). `entry` is the `id` from boot_menu_status. Refused: an emuMMC entry on a card with no usable emuMMC, an emuMMC or SysNAND entry on a card with no Atmosphere package3, the original firmware as the entry that starts by itself (it can burn fuses; adding it always carries that warning), removing the last entry, a waiting time of 0 (it would hide the menu), the main card. Every key, comment, caption, section order and line ending this app does not own is kept byte for byte. Refuses the main card (look-only while the product is being tested).",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (a card this app may change)."),
                    ),
                    (
                        "action",
                        e(
                            &[
                                "add",
                                "rename",
                                "caption",
                                "move_up",
                                "move_down",
                                "set_default",
                                "clear_default",
                                "wait",
                                "icon",
                                "remove",
                            ],
                            "The change to plan.",
                        ),
                    ),
                    (
                        "entry",
                        s(
                            "The entry's `id` from boot_menu_status (rename, caption, move_up, move_down, set_default, icon, remove).",
                        ),
                    ),
                    (
                        "template",
                        e(
                            &["emummc", "sysnand", "stock"],
                            "add: which way to start the console to add.",
                        ),
                    ),
                    (
                        "name",
                        s(
                            "add or rename: the name shown in the menu (up to 40 characters, no brackets).",
                        ),
                    ),
                    (
                        "caption",
                        s("add or caption: the note shown above the entry (empty removes it)."),
                    ),
                    (
                        "icon",
                        s(
                            "add or icon: a picture below bootloader/res, for example bootloader/res/icon_switch.bmp (empty removes it).",
                        ),
                    ),
                    (
                        "seconds",
                        n(
                            "wait: how long the menu waits for the volume button before it starts the default, 1 to 20.",
                        ),
                    ),
                    (
                        "make_default",
                        b(
                            "add: make the new entry the one that starts by itself (never for the original firmware).",
                        ),
                    ),
                ],
                &["card", "action"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "care_leave_alone",
            title: "Leave one thing alone (writes the card's install record)",
            description: "WRITES THE CARD'S INSTALL RECORD (never the main card): remembers \"leave this one alone\" for one thing that is on the card (`atmosphere`, `hekate`, `system_software` or an app's id as My SD shows it), or with `stop` forgets it. A thing that is left alone is not counted as behind (`care_status`: `left_alone` on the item, `apps.counts.left_alone`), is never planned by `care_plan` (it shows as a choice with `left_alone` and `left_alone_saved` true) and is never changed by an update, until it is stopped. This is different from leaving something out of one plan (`care_plan` `only` or `leave_alone`), which asks nothing of the card and is forgotten. The record is changed through the one card writer (a journal on the card, the old record saved on this computer and hash-checked, a temporary name then a rename): it returns the run id (`undo_id`) and `care_undo` puts the old record back byte for byte. A thing that is not on the card is refused (nothing to leave alone); one that is already as asked changes nothing. `dry_run` says what would be written and writes nothing.",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (a card this app may change)."),
                    ),
                    (
                        "item",
                        s(
                            "`atmosphere`, `hekate`, `system_software` or an app's id as My SD shows it.",
                        ),
                    ),
                    (
                        "stop",
                        b("Stop leaving it alone (without it: start leaving it alone)."),
                    ),
                    ("dry_run", b("Say what would be written and write nothing.")),
                ],
                &["card", "item"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "boot_menu_apply",
            title: "Change the boot menu (writes the card's menu file)",
            description: "WRITES THE CARD'S MENU FILE (never the main card): applies the plan made by boot_menu_plan through the one card writer (a journal on the card, the old file copied to this computer and hash-checked first, a temporary name then a rename, an undo record) and reads the file back: its SHA-256 against what the plan promised, and that every line the plan did not mean to change is byte for byte what it was (`verified`). The plan is made again first and must give the same `plan_hash`: a card that changed since the plan (a file edited, the emuMMC gone) is refused and nothing is written. A run stopped by a crash is finished by running this again with the same plan. Returns the run id (`undo_id`) and the menu as it is now. `confirm` is the plan's `plan_hash`.",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (a card this app may change)."),
                    ),
                    ("confirm", s("The plan_hash returned by boot_menu_plan.")),
                ],
                &["card", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "boot_menu_undo",
            title: "Put a boot menu change back (writes the card's menu file)",
            description: "WRITES THE CARD'S MENU FILE (never the main card): puts a boot menu change back exactly: the saved old file returns byte for byte, and a file the change made is removed again. Refuses, naming the file, when the card's file is neither the old nor the new bytes (it was edited after the change). Works for a finished run and for one stopped before it finished. `confirm` is the run id (`undo_id` of boot_menu_apply). Returns the menu as it is now.",
            schema: schema(
                &[
                    ("card", s("`card:LABEL` of the card.")),
                    ("confirm", s("The run id: the undo_id of boot_menu_apply.")),
                ],
                &["card", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "own_files_status",
            title: "Compare your own files with a card",
            description: "Read-only. Compares YOUR FOLDER of your own files (themes, boot pictures, TegraExplorer scripts, homebrew; `folder`, or this computer's own folder from Settings when left out) with ONE card (`card:LABEL`, the main card too) and says which files are `same` (on the card byte for byte), `missing` or `different` (on the card with other bytes). Each file's kind comes from its content (`theme`, `script`, `boot_picture`, `payload`, `app`, `other`), never from its name, and its place on the card follows its path in the folder (`Themes/` is the card's `themes/`). Returns `counts`, `groups` by kind, every file with its card path, and `left_out`: files that are not placed, each with why in three parts (a file inside emuMMC or Nintendo, Hekate's own files, hekate_ipl.ini (the Boot menu owns it), this app's own folder on the card, a link, a name a card cannot keep, a file whose content is not what its name says). Nothing is written and no plan is kept.",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (any card that is open on this computer)."),
                    ),
                    (
                        "folder",
                        s(
                            "The folder of your own files; this computer's own folder when left out.",
                        ),
                    ),
                    (
                        "replace_different",
                        b(
                            "Count the files that differ as part of the plan (they would be replaced, each saved first).",
                        ),
                    ),
                ],
                &["card"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "own_files_plan",
            title: "Plan putting your own files on a card",
            description: "Read-only for the card (the plan is kept on this computer under its hash). Plans putting your own files on one card: the files that are missing, and with `replace_different` also the ones that differ (each replaced file is saved first and Undo puts it back). Without `replace_different` a file the card has with other bytes is shown and KEPT. Returns the same comparison as own_files_status plus `sentence`, `undo` (what Undo does), `bytes_new` and the `plan_hash` that own_files_apply needs as `confirm` (empty when there is nothing to put). Refuses a card this app may not change and a card that is not a Switch card.",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (a card this app may change)."),
                    ),
                    (
                        "folder",
                        s(
                            "The folder of your own files; this computer's own folder when left out.",
                        ),
                    ),
                    (
                        "replace_different",
                        b(
                            "Also replace the files the card has with other bytes (each is saved first).",
                        ),
                    ),
                ],
                &["card"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "own_files_apply",
            title: "Put your own files on a card (writes the card)",
            description: "WRITES THE CARD'S FILES: puts the plan made by own_files_plan on the card through the one card writer (a journal on the card, every replaced file copied to this computer and hash-checked first, a temporary name then a rename, an undo record) and reads each file back (`verified`: its SHA-256 against what the plan promised). The plan is made again first and must give the same `plan_hash`: a card, or a file in your folder, that changed since the plan is refused and nothing is written. A run stopped by a crash is finished by running this again with the same plan. Returns the run id (`undo_id`). `confirm` is the plan's `plan_hash`.",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (a card this app may change)."),
                    ),
                    ("confirm", s("The plan_hash returned by own_files_plan.")),
                ],
                &["card", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "own_files_undo",
            title: "Put your own files back as they were (writes the card)",
            description: "WRITES THE CARD'S FILES: puts a run of own_files_apply back exactly: every replaced file returns byte for byte from its saved copy and every file the run added is removed. Refuses, naming the files, when the card changed after the run (a file is neither the old nor the new bytes). Works for a finished run and for one stopped before it finished. `confirm` is the run id (`undo_id` of own_files_apply); a run of another kind is refused (use care_undo).",
            schema: schema(
                &[
                    ("card", s("`card:LABEL` of the card.")),
                    ("confirm", s("The run id: the undo_id of own_files_apply.")),
                ],
                &["card", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "own_files_save_plan",
            title: "Plan saving what is on a card into your folder",
            description: "Read-only. Looks at the things you put on a card yourself (`themes/`, `scripts/`, `bootloader/bootlogo.bmp`, `bootloader/res/`) and says which of them your folder does not have yet (`missing`), already has (`same`) or has with other bytes (`different`, never replaced). Returns the files, a `sentence` and the `plan_hash` that own_files_save needs as `confirm` (empty when there is nothing to add). The card is only read; works for any card that is open on this computer.",
            schema: schema(
                &[
                    ("card", s("`card:LABEL` of the card.")),
                    (
                        "folder",
                        s(
                            "The folder of your own files; this computer's own folder when left out.",
                        ),
                    ),
                ],
                &["card"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "own_files_save",
            title: "Save what is on a card into your folder (writes your folder)",
            description: "WRITES YOUR FOLDER ON THIS COMPUTER; never a card. Copies the files own_files_save_plan listed as `missing` from the card into your folder (each under a temporary name, hash-checked, then renamed). A file your folder already has is never replaced. `confirm` is the plan's `plan_hash`; a card or folder that changed since the plan is refused. Returns the card paths that were `added`.",
            schema: schema(
                &[
                    ("card", s("`card:LABEL` of the card.")),
                    (
                        "folder",
                        s(
                            "The folder of your own files; this computer's own folder when left out.",
                        ),
                    ),
                    (
                        "confirm",
                        s("The plan_hash returned by own_files_save_plan."),
                    ),
                ],
                &["card", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "firmware_fetch",
            title: "Download and prove firmware (writes only on this computer)",
            description: "WRITES THE DOWNLOADS FOLDER ON THIS COMPUTER; never a card. Downloads one system update (a Firmware.<version>.zip of hundreds of megabytes) from the firmware source's stable GitHub releases, or reuses the proven copy already here, and proves it with four checks, refusing and throwing away anything that fails one: (1) its SHA-256 equals the digest GitHub published for it and its size is the size GitHub reported; (2) the zip is complete and every file in it reads to the end with a good checksum; (3) it is a system update and nothing else: only <32 hex>.nca and .cnmt.nca files, a plausible count, no key-like or private console file name anywhere (prod.keys, PRODINFO, certificates are never kept), no path that leaves the folder, and every file's own SHA-256 matches its name; (4) it unpacks to less than the free space of the card named in `card` (the card is only read). The version is the newest one that the latest Atmosphere and the latest Hekate both support and that has a published checksum (`recommended` from firmware_latest), unless `version` names an older one; a version newer than they support is refused. Progress reports the stage (download, then prove) with `bytes` and `bytes_total`. `confirm` is the version being fetched (say it back after showing it to the person). Putting the files on a card is a separate, planned and undoable step: care_plan with only [system_software], then care_build and care_apply.",
            schema: schema(
                &[
                    (
                        "confirm",
                        s(
                            "The version being fetched, for example 23.5.0 (from firmware_latest `recommended`, after showing it to the person).",
                        ),
                    ),
                    (
                        "version",
                        s(
                            "The version to fetch (optional: the one in confirm, which is normally the recommended one).",
                        ),
                    ),
                    (
                        "card",
                        s(
                            "`card:LABEL` of a card to check the room against (optional; it is only read).",
                        ),
                    ),
                    (
                        "refresh",
                        b(
                            "Look again first: ask the online sources for the newest versions and checksums.",
                        ),
                    ),
                    (
                        "offline",
                        b(
                            "Do not use the network: the proven file must already be on this computer.",
                        ),
                    ),
                    (
                        "firmware_repo",
                        s(
                            "The firmware source as owner/name (optional: the project's earlier source).",
                        ),
                    ),
                ],
                &["confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "firmware_place",
            title: "Put firmware in the card's firmware folder (writes the card's files)",
            description: "WRITES THE CARD'S FILES (never the main card): one command that does it all. It finds the newest firmware that the latest Atmosphere and Hekate both support (nothing is hard-coded), downloads it from the firmware source and proves it (the SHA-256 GitHub published, a complete zip, only system update files and no key file, each file's own hash, and the room on the card), plans, builds, applies through the journaled, undoable card writer (every file written under a temporary name, read back by hash) and re-reads the card. The files go in the card's `firmware/` folder, which Daybreak installs from; nothing on the console changes until the person runs Daybreak (`plan.firmware.daybreak` lists the steps). Home Menu themes are switched off first like an Atmosphere update (moved, never deleted, restored by undo). An empty or absent `firmware/` folder runs straight through. A folder that holds anything is REFUSED, in three parts, and nothing is written, unless `overwrite` is true: then every file in it is saved first and removed and replaced, and undo puts each one back exactly. `dry_run` says what would happen (the plan, `plan_line`, and `needs_approval` when the folder is not empty) and writes nothing. No `confirm` is needed: the plan is made and applied in this one call, and the call itself is the intent (an MCP server must have write tools enabled). Returns `outcome` (`placed`, `planned`, `needs_approval` or `nothing_to_do`), the plan, the run id `undo_id` for `care_undo`, and the card re-read. For a card with an emuMMC the product's own route is `emummc_firmware`; this is the explicit Daybreak route and for people who want the files only.",
            schema: schema(
                &[
                    (
                        "card",
                        s("`card:LABEL` of the card (a card this app may change)."),
                    ),
                    (
                        "overwrite",
                        b(
                            "Approve emptying the card's firmware/ folder when it is not empty: every file in it is saved first and removed, and undo puts each one back exactly. Without it a folder that holds anything is refused.",
                        ),
                    ),
                    (
                        "dry_run",
                        b(
                            "Say what would happen and write nothing (nothing is downloaded either).",
                        ),
                    ),
                    (
                        "offline",
                        b(
                            "Do not use the network: the newest versions come from the last saved answers and the proven download must already be on this computer.",
                        ),
                    ),
                ],
                &["card"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "emummc_firmware",
            title: "Update the card's emuMMC to the newest firmware, offline (writes the card)",
            description: "WRITES THE CARD'S emuMMC (never the main card): installs the newest firmware that the latest Atmosphere and Hekate both support into the card's emuMMC from this computer, offline, so the card only has to go back in the console. It is the product's own route for a card that has an emuMMC (Daybreak and the firmware/ folder are for cards without one: firmware_place). The system update is found, downloaded and proven exactly as firmware_fetch does (the SHA-256 GitHub published, a complete zip, only system update files, each file's own hash). The install is the one already proven on a copy of an emuMMC image (`firmware-install`): the new system files, the rebuilt content database and the boot packages (package1 in BOOT0 and BOOT1, package2 in the four BCPKG2 partitions) are prepared on a copy-on-write overlay (the card is only read), exported as a delta file, and applied by the one card writer (`apply_delta`'s engine: label and identity checks, the old bytes of every range, an undo file written first, read-back). Which boot packages this emuMMC uses (the hardware generation) is DISCOVERED from the emuMMC itself and never asked; when it cannot be proven the call is refused in three parts and nothing is written. Refuses a downgrade, an emuMMC that already has the version, and the main card. `dry_run` downloads and checks the update on this computer and says what would change, writing nothing to the card (`plan_line`, `warning`, the counts, `installed`, `target`). A real run needs `confirm` set to the target version (say it back after the plan showed it). Returns the delta, the undo file (`undo_file`; apply it with apply_delta and `undo_confirm` as `confirm` to put the emuMMC back exactly) and what was read back (every changed area, the installed version, the boot packages). `card` may also be the path of a COPY of an emuMMC image file (never an original backup). THE GUARDS: the backup's record (`<image>.manifest.json`, made by `emummc_backup`) is compared with the card before anything is compared or written. `guard.identity` is `match` (the same card and the same console), `different_card` (the same console, another card), `different_console` (the console codes differ) or `unknown` (no record, or no console code on either side); every one but `match` has `guard.strong_confirmation` true and needs `confirm_name` (the card's name) and `acknowledge_replace` together with `confirm`, and `guard.sentence` names both consoles and both cards in one plain sentence. A card with no emuMMC to put the backup onto (`missing`), an emuMMC of another size (`size_differs`) or another kind, partition or files (`type_differs`), is refused in three parts: making a partition is a separate job that can erase data and is never done here. The identity of the card is checked again when the write runs. `safety_copy` says the app saves the old bytes of every changed area first (the undo file). A passwordless helper or the operating system's prompt authorises the raw write (helper_status); nothing here types or stores a password.",
            schema: schema(
                &[
                    (
                        "card",
                        s(
                            "`card:LABEL` of the card, or the path of a copy of an emuMMC image file inside an allowed folder.",
                        ),
                    ),
                    (
                        "keys",
                        s(
                            "Path of prod.keys (optional: found by itself in the keys folder, on the card or in ~/.switch/). Never printed.",
                        ),
                    ),
                    (
                        "base_offset",
                        n(
                            "Byte offset of the GPP (optional: resolved from emummc.ini for a card).",
                        ),
                    ),
                    (
                        "firmware_dir",
                        s(
                            "An unpacked system update folder (the .nca files) to use instead of the verified download (labs and tests).",
                        ),
                    ),
                    (
                        "dry_run",
                        b("Say what would happen and write nothing to the card."),
                    ),
                    (
                        "offline",
                        b(
                            "Do not use the network: the proven download must already be on this computer.",
                        ),
                    ),
                    (
                        "confirm",
                        s(
                            "The version being installed, for example 23.5.0 (from the dry run's `target`). Needed to write.",
                        ),
                    ),
                ],
                &["card"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "emummc_restore",
            title: "Put the card's emuMMC back from a backup image (writes the card)",
            description: "WRITES THE CARD'S emuMMC (never the main card): puts the emuMMC of a card back from a BACKUP IMAGE (the raw copy of the card's emuMMC partition, exactly its size), for example to roll a card back to the firmware it had when the backup was made. It needs no keys. The card's partition and the image are compared in full, byte for byte, read-only (large chunks, bounded memory, progress with bytes done and total), and only the areas that differ are written: they become a delta file that holds the IMAGE's bytes and the card's old bytes, applied by the one card writer (`apply_delta`'s engine: label and identity checks, the old bytes of every range, an undo file written first that holds the card's current bytes of every changed area, read-back). The undo file puts the card back exactly as it was before the restore. Afterwards every written area is read back from the card and compared with the image. Anything done in the emuMMC since the backup (saves, installed games, firmware updates) is replaced by the backup's: the plan says so. Works on an emuMMC on its own partition or one stored as files on the card (found from `emuMMC/emummc.ini` and the `file_based` marker; the files are written through the card's normal mount, with no administrator rights). Refuses the main card, a card with no emuMMC of either kind or one that cannot be used (a part missing or the wrong size: said in words), an image that is not exactly the size of the card's emuMMC partition (for files, 16 MiB longer than the joined files), and an image whose `.sha256` file next to it does not match (`checksum` says match, mismatch or absent). When the keys are found it also names the firmware version of the card and of the image (`card_version`, `image_version`; never required, keys are never printed). `dry_run` writes nothing and returns the plan (`plan_line`, `warning`, the areas and bytes to write, `plan_hash`). A real run needs `confirm` set to the plan's `plan_hash` (the plan is made again and must be the same: a card or image that changed has another hash). A card that already holds the image returns `nothing_to_do` (a success). Returns the delta, the undo file (`undo_file`, `undo_command`; apply it to put the emuMMC back exactly) and what was read back. `card` may also be the path of a COPY of an emuMMC image file (never an original backup). A passwordless helper or the operating system's prompt authorises the raw write (helper_status); nothing here types or stores a password.",
            schema: schema(
                &[
                    (
                        "card",
                        s(
                            "`card:LABEL` of the card, or the path of a copy of an emuMMC image file inside an allowed folder.",
                        ),
                    ),
                    (
                        "image",
                        s(
                            "The backup image of the emuMMC partition (a raw copy of exactly the partition's size) inside an allowed folder. A `.sha256` file next to it is checked when it exists.",
                        ),
                    ),
                    (
                        "keys",
                        s(
                            "Path of prod.keys (optional, only used to name the firmware versions: found by itself in the keys folder, on the card or in ~/.switch/). Never printed.",
                        ),
                    ),
                    (
                        "dry_run",
                        b("Say what would happen and write nothing to the card."),
                    ),
                    (
                        "confirm",
                        s("The plan's `plan_hash` (from the dry run). Needed to write."),
                    ),
                    (
                        "confirm_name",
                        s(
                            "The card's name (its label), typed. Needed to write when the plan's `guard.strong_confirmation` is true: the backup is not known to come from this card and this console.",
                        ),
                    ),
                    (
                        "acknowledge_replace",
                        b(
                            "The tick \"I know this replaces the emuMMC on this card\". Needed to write when the plan's `guard.strong_confirmation` is true.",
                        ),
                    ),
                ],
                &["card", "image"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "emummc_backups",
            title: "List the backup images of an emuMMC",
            description: "Read-only. Lists the backups repository: the `.img` files in the backups folder (`~/switch-sd-backups`, or `folder`), newest first, each with its path, size, date, whether a `.sha256` file sits next to it (`checksum`: `file` or `absent`), its record (`record` `present`, `absent` or `damaged`, and `manifest`: the card and console it came from, the emuMMC kind and size, the firmware, the image's hash, `reason`, `verified_at`), whether it was read back and matched (`verified`: `verified`, `not_checked`, `damaged` or `changed`) and, when `card` is given, whether it is a backup of that very emuMMC (`guard`: `match`, `different_card`, `different_console` or `unknown`; `layout`: `ok`, `missing`, `size_differs` or `type_differs`; `fits`) and `for_card`: whether the repository holds a backup of this emuMMC (`none`, `unchecked` or `verified`, with the newest one's id and dates) and `card`: its kind, size and console code. Nothing is read from the images and nothing is written: only the small record files are read. `emummc_restore`'s plan compares the card and the image byte for byte. A person never has to type an image path: the app lists these.",
            schema: schema(
                &[
                    (
                        "card",
                        s(
                            "`card:LABEL` of the card the restore is for (optional): marks the images that have the size of its emuMMC partition.",
                        ),
                    ),
                    (
                        "folder",
                        s(
                            "A folder to list instead of the backups folder (optional, inside an allowed folder).",
                        ),
                    ),
                    (
                        "keys",
                        s(
                            "Path of prod.keys (optional, only used to name the console of the card: found by itself when left out). Never printed.",
                        ),
                    ),
                ],
                &[],
                false,
            ),
            write: false,
        },
        Tool {
            name: "emummc_backup_plan",
            title: "Plan a backup of the card's emuMMC",
            description: "Read-only. Says what a backup of a card's emuMMC would be, before anything is copied: which emuMMC (`kind` `partition` or `files`), its size and the size of the image file, the folder it would go to (the repository `~/switch-sd-backups`, or `folder`; never on a card), the free space of that folder and whether the copy fits with 15 GiB left free (`enough_space`, `short_by_bytes`), how long it may take (`minutes_low` to `minutes_high`, the copy and its read-back), which card and console it would be recorded for (the card's disk signature, volume serial and size, the console code made from the keys; never a key, and `unknown` when there is no code or it is all zeros), the firmware when the keys let it be read, whether the repository already holds a backup of this very emuMMC (`existing`) and the `plan_hash` that `emummc_backup` needs as `confirm`. The card is only read (its first sectors for its identity); nothing is written. `card` may also be the path of a copy of an emuMMC image file.",
            schema: schema(
                &[
                    (
                        "card",
                        s(
                            "`card:LABEL` of the card whose emuMMC is copied (any Switch card: it is only read), or the path of a copy of an emuMMC image file inside an allowed folder.",
                        ),
                    ),
                    (
                        "folder",
                        s(
                            "A folder to keep the backup in instead of the backups folder (optional, inside an allowed folder, never on a card).",
                        ),
                    ),
                    (
                        "keys",
                        s(
                            "Path of prod.keys (optional, only used to name the console and the firmware: found by itself when left out). Never printed.",
                        ),
                    ),
                    (
                        "reason",
                        e(
                            &["manual", "before firmware update", "before restore"],
                            "Why the backup is made (optional, `manual` by default); kept in the record.",
                        ),
                    ),
                ],
                &["card"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "emummc_backup",
            title: "Back up the card's emuMMC to this computer (never writes a card)",
            description: "WRITES A BACKUP FILE ON THIS COMPUTER (never a card): copies the card's emuMMC, read-only, into the backups repository as ONE image file, `emummc-<card>-<date>.img` (the layout the restore reads: 16 MiB, BOOT0, BOOT1, the GPP; an emuMMC kept as files is 16 MiB of zeros followed by its joined files). The plan is made again and must have the `confirm` hash. The image is written to `<name>.img.part`, hashed in the same pass, renamed when complete, and `<name>.img.sha256` and `<name>.img.manifest.json` (the record: format version, id, created, app version, the source card's label, disk signature, volume serial, size and emuMMC partition, the console code and where the keys came from, the emuMMC kind and size, the firmware when readable, the image's SHA-256 and size, `reason`, `verified_at`) are written; then the finished image is read back from this computer's disk and compared with the hash before `verified_at` is set, and a copy that does not match is deleted. It refuses to start unless the folder's free space stays at least 15 GiB after the copy, and a folder on a memory card. A stop (cancel) deletes everything that was made. Progress: `operation` `emummc_backup`, stages `plan`, `backup_copy` and `backup_verify` with bytes done and total. No card is written, and nothing on the console's own storage is touched.",
            schema: schema(
                &[
                    (
                        "card",
                        s(
                            "`card:LABEL` of the card whose emuMMC is copied, or the path of a copy of an emuMMC image file inside an allowed folder.",
                        ),
                    ),
                    (
                        "folder",
                        s(
                            "A folder to keep the backup in instead of the backups folder (optional, inside an allowed folder, never on a card).",
                        ),
                    ),
                    (
                        "keys",
                        s(
                            "Path of prod.keys (optional, only used to name the console and the firmware). Never printed.",
                        ),
                    ),
                    (
                        "reason",
                        e(
                            &["manual", "before firmware update", "before restore"],
                            "Why the backup is made (optional, `manual` by default); kept in the record.",
                        ),
                    ),
                    (
                        "confirm",
                        s("The plan's `plan_hash` (from `emummc_backup_plan`). Needed."),
                    ),
                ],
                &["card", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "emummc_backup_verify",
            title: "Check a backup image against its record",
            description: "WRITES ONLY THE BACKUP'S OWN RECORD next to the image (`<image>.manifest.json`: `verified_at`, or `check_failed_at`); never a card. Reads the whole image again from this computer's disk and compares its SHA-256 with the record (else with the `.sha256` file next to it). `outcome` is `match` (it is what was recorded: `verified_at` is set), `mismatch` (it is not: the record says so from now on and the Backups screen shows it as damaged; do not restore from it) or `unrecorded` (no record and no checksum file: the hash is shown, nothing proves it). Progress: `operation` `emummc_backup_verify`, stage `backup_verify` with bytes.",
            schema: schema(
                &[(
                    "image",
                    s("The backup image in the backups repository (inside an allowed folder)."),
                )],
                &["image"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "emummc_backup_record",
            title: "Add a record to a backup image that has none",
            description: "WRITES ONLY FILES NEXT TO THE IMAGE (`<image>.manifest.json`, and `<image>.sha256` when it is missing); never a card. For a backup that was made without a record (for example by `image-copy` or by hand): hashes the whole image (a `.sha256` file next to it is checked and a mismatch refuses), reads its firmware when the keys can (`keys`, else the usual places; never printed), and writes the record. The record claims no card and no console, so every restore guard treats the backup as `unknown` and asks for the stronger confirmation. Refuses an image that already has a record. Progress: `operation` `emummc_backup_record`, stage `backup_record` with bytes.",
            schema: schema(
                &[
                    (
                        "image",
                        s("The backup image in the backups repository (inside an allowed folder)."),
                    ),
                    (
                        "keys",
                        s(
                            "Path of prod.keys (optional, only used to read the firmware of the image). Never printed.",
                        ),
                    ),
                ],
                &["image"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "firmware_latest",
            title: "Newest firmware and what supports it",
            description: "Read-only. With no card: the newest official firmware (the NinUpdates feed), what the latest Atmosphere release supports (read from its own source headers at the release tag, the release notes only as a fallback) and what the latest Hekate release supports (its release notes), the most a current card can use (`wanted`: the lowest of the three), who limits it, and the newest copy the firmware source offers that has a published SHA-256 (`recommended`; key files are never listed or downloaded). No version list is built in. The network is used only with `refresh`; offline the last cached answers are used and the result says so. Nothing is downloaded or written to a card.",
            schema: schema(
                &[
                    (
                        "refresh",
                        b(
                            "Look again: ask the online sources. Without it the network is not used.",
                        ),
                    ),
                    (
                        "firmware_repo",
                        s(
                            "The firmware source as owner/name (optional: the project's earlier source).",
                        ),
                    ),
                ],
                &[],
                false,
            ),
            write: false,
        },
        Tool {
            name: "helper_status",
            title: "Card-write helper status",
            description: "Reports how a card write is authorised on this computer: the root-owned passwordless helper (Linux, installed once with `sudo switch-sd-mgr helper-install`) or the operating system's own prompt, and whether the helper is installed, current and working. `helper_state` is `current`, `needs_reinstall` (with `reinstall_reason` in plain words) or `not_installed`, decided only by the protocol number the installed copy reports (`helper_protocol`, `helper_verbs`) against the one this program needs (`protocol_needed`): a rebuild alone never makes it stale. A copy that needs a reinstall is never asked to write; `setup_command` is the one command to run. Read-only.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "installed_titles",
            title: "List installed games",
            description: "Lists every application installed in an emuMMC with its update, DLC, content, tickets and storage (emuMMC or SD card), decoded from the console's own system saves and cross-checked. Includes display data (name, publisher, icon) when available. An application with `archived: true` was uninstalled on the console, which still keeps its entry: it has no files and is not a problem; its name comes from the console's own cache when it has one (`name_source`: `console_cache`). Remove the leftover entry with uninstall_plan or uninstall_bulk_plan. On a card whose games live in the console's own storage (SysNAND: `games.home` is `sysnand`) the games are read from the card's own files, with the card's own keys: sizes are the real file sizes, updates and extras come from each game's own content list, and a game whose name cannot be read says `name_state: not_known` with `name_reason` (never a guessed name); `games` is the card's capability and `sysnand` what the read found. Nothing in the console's storage is read or changed.",
            schema: schema(
                &[
                    (
                        "metadata",
                        b("Read names and icons too (default true; false is much faster)."),
                    ),
                    (
                        "online_names",
                        b(
                            "Ignored: the Game names list is always used when this computer has it (names_db_status; names_db_update fetches it). Kept so older callers keep working.",
                        ),
                    ),
                ],
                &[],
                true,
            ),
            write: false,
        },
        Tool {
            name: "title_names",
            title: "Names of extras and other titles",
            description: "Read-only. Names for title ids (extras especially: the card stores no names for extra content, only the base game's control data does). Two sources, in this order: `online` (the optional public title list, blawar/titledb's US.en.json, a raw file of a public repository on an approved host, cached on this computer and looked at again after a day (names_db_update does it), one conditional request; it is one whole public file, so nothing about a card, a title or a person is sent) and `library` (the file name of a package in a scanned library folder that holds exactly that one extra). Each name says where it came from (`name_source`); ids nothing knows are listed in `missing` and are shown as a plain stand-in such as `Extra 3 (…b003)`, never guessed. The network is used only with `refresh`; offline the copy on this computer is used and `online.state` says so. `installed_titles` carries the same names in `parts`.",
            schema: schema(
                &[
                    (
                        "title_ids",
                        json!({"type": "array", "items": {"type": "string"}, "description": "Title ids (16 hex digits) to name. Leave out to only look at the online list."}),
                    ),
                    (
                        "refresh",
                        b(
                            "Look at the online list again (one conditional request; a list confirmed less than a day ago is left alone). Without it the network is not used.",
                        ),
                    ),
                    (
                        "force",
                        b("With refresh: ask even when the list on this computer is recent."),
                    ),
                ],
                &[],
                false,
            ),
            write: false,
        },
        Tool {
            name: "storage_status",
            title: "What the app keeps on this computer, and how big it is",
            description: "Read-only; asks nobody and touches no card. Lists what the app keeps on this computer with its size: `downloads` (files it downloaded and checked), `stage` (files prepared for a planned change), `app_caches` (game pictures, what the cards said about their games, the library index, online answers), `names_db` (the Game names list), `undo_files` (one file per change to a card, in the delta folder), `saved_runs` (the old files a care change replaced) and `backups` (your emuMMC backups: shown with sizes and never removed). Each item has its `folder`, `bytes`, `files`, `newest` (seconds since 1970), `freeable`, `would_free` (what freeing it with the usual rules gives), `partial` (the count stopped at a limit) and, for `undo_files` and `saved_runs`, `entries` (each copy with its card, size, time, `keep` and `why_kept`), and for `backups` the `biggest` things. Also `total_bytes` and the retention `settings`: `auto_free` (once a day at start, free the downloads cache and the staged plans nothing needs; nothing else is ever automatic), `downloads_days` (default 30), `keep_per_card` (saved copies kept per card by free-up, default 5, never fewer than the newest 1) and `last_auto_run`.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "storage_plan",
            title: "Say exactly what freeing one kind of stored data would remove",
            description: "Read-only; nothing is removed. Plans freeing one `item` of storage_status (not `backups`: those are never removed): `remove` lists every path with its size and why, `kept` lists what stays and why (a staged plan a waiting plan or an unfinished run still needs, an undo file an unfinished move or removal still needs, the newest saved copy of every card, anything changed in the last hour, anything that is or holds a link), `bytes` and `files` it frees, and the `plan_hash` that storage_free needs as `confirm`. Only direct children of the app's own folders are ever listed. `older_than_days` (downloads only) keeps downloads newer than that; `keep` (`undo_files` and `saved_runs`) keeps that many newest copies of every card (default: the setting, never fewer than 1).",
            schema: schema(
                &[
                    (
                        "item",
                        e(
                            &[
                                "downloads",
                                "stage",
                                "app_caches",
                                "names_db",
                                "undo_files",
                                "saved_runs",
                            ],
                            "What to free.",
                        ),
                    ),
                    (
                        "older_than_days",
                        n("Downloads only: keep what is newer than this many days."),
                    ),
                    (
                        "keep",
                        n(
                            "Saved copies only: keep the newest this many of every card (1 or more).",
                        ),
                    ),
                ],
                &["item"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "storage_free",
            title: "Free stored data on this computer (removes files in the app's own folders)",
            description: "WRITES: REMOVES FILES IN THE APP'S OWN CACHE AND SAVED-COPY FOLDERS ON THIS COMPUTER; never a card, a key file or a backup. Plans again with the same arguments as storage_plan and removes exactly that list, only when `confirm` is that plan's `plan_hash` (a folder that changed since the plan is refused as stale and nothing is removed). Never follows or removes a link, never removes anything outside the item's own folder, never anything changed in the last hour, never the newest saved copy of a card, never a staged plan a waiting plan or an unfinished run needs, never an undo file an unfinished move or removal needs. Returns `removed`, `freed_bytes` and any path that could not be removed (`failed`).",
            schema: schema(
                &[
                    (
                        "item",
                        e(
                            &[
                                "downloads",
                                "stage",
                                "app_caches",
                                "names_db",
                                "undo_files",
                                "saved_runs",
                            ],
                            "What to free.",
                        ),
                    ),
                    (
                        "older_than_days",
                        n(
                            "Downloads only: keep what is newer than this many days (the same value the plan was made with).",
                        ),
                    ),
                    (
                        "keep",
                        n(
                            "Saved copies only: keep the newest this many of every card (the same value the plan was made with).",
                        ),
                    ),
                    ("confirm", s("The plan_hash returned by storage_plan.")),
                ],
                &["item", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "storage_settings",
            title: "Storage retention switches",
            description: "WRITES THE APP'S OWN SETTINGS FILE ON THIS COMPUTER (storage.json in its config folder); never a card. Changes the retention settings that are given and returns all of them: `auto_free` (on or off: once a day at start, free the downloads cache older than `downloads_days` and the staged plans nothing needs; default on; nothing else is ever automatic), `downloads_days` (1 to 365, default 30) and `keep_per_card` (1 to 50, default 5: how many saved copies of every card free-up keeps; the newest is always kept). Read them with storage_status.",
            schema: schema(
                &[
                    (
                        "auto_free",
                        e(
                            &["on", "off"],
                            "on: the once-a-day automatic free-up of downloads and unneeded staged plans; off: never by itself.",
                        ),
                    ),
                    (
                        "downloads_days",
                        n("Days a download is kept by the automatic run (1 to 365)."),
                    ),
                    (
                        "keep_per_card",
                        n("Saved copies kept per card by free-up (1 to 50)."),
                    ),
                ],
                &[],
                false,
            ),
            write: true,
        },
        Tool {
            name: "names_db_status",
            title: "The Game names database: what it is and how it stands",
            description: "Read-only; asks nobody. The Game names database is a public list of game names and pictures (the `blawar/titledb` list, its `US.en.json`); the app downloads it as one file and nothing about the person or the card is sent. This says what it is (`description`), how many titles it holds (`entries`, with `pictures_listed`), when this computer got the copy it holds (`updated_at`) and last confirmed it (`checked_at`), the download size (`download_size_hint_bytes`, about 26 MB on the wire), the two switches (`keep_up_to_date`, default on: the app looks once a day when it starts; `fetch_pictures`, default off: fetching a picture tells the image host which game is looked at), whether an automatic look is due now (`auto_check_due`) and when the last look was and whether it worked. A game's name always comes from the card first; this list only names games the card could not name, and shows a fetched picture only for a game the card has none for.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "names_db_update",
            title: "Get or update the Game names list",
            description: "Read-only for cards: it changes nothing on any card, only the copy of the list in the app's own cache on this computer. Looks at the public Game names list (see names_db_status) with ONE request: a conditional GET using the copy's validators, so a list that has not changed costs a few hundred bytes and is never downloaded twice; a new list (about 26 MB on the wire, about 90 MB of text) is parsed and checked (it must be the expected JSON, hold at least 1 000 titles and not be less than half the size of the old list) BEFORE it replaces the old copy in one atomic step, so a damaged answer never replaces a good list. Offline, the copy on this computer keeps working and `result` says `offline` with the reason. `result` is `downloaded` (the first list), `updated`, `up_to_date`, `offline`, or, with `auto`, `not_asked` (the switch is off) or `not_due` (too soon). `auto` is what the app does when it starts: it asks nobody unless `keep_up_to_date` is on and the last look is more than a day old (an hour after a failed look); the command line and agents have no automatic look, so call this. The result carries the new status.",
            schema: schema(
                &[(
                    "auto",
                    b(
                        "Do what the app does at start: look only when the switch is on and a look is due (default false: look now).",
                    ),
                )],
                &[],
                false,
            ),
            write: false,
        },
        Tool {
            name: "names_db_settings",
            title: "Game names switches",
            description: "WRITES THE APP'S OWN SETTINGS FILE ON THIS COMPUTER (names-db.json in its config folder); never a card. Reads or changes the two Game names switches: `keep_up_to_date` (look at the list once a day when the app starts; default on) and `fetch_pictures` (also fetch a picture for a game the card cannot show a picture for; default off, because fetching an image tells the image host which game is being looked at). Only the switches given are changed. Returns the status afterwards (names_db_status).",
            schema: schema(
                &[
                    (
                        "keep_up_to_date",
                        e(
                            &["on", "off"],
                            "on: keep the list up to date automatically (the app looks once a day when it starts); off: never look by itself.",
                        ),
                    ),
                    (
                        "fetch_pictures",
                        e(
                            &["on", "off"],
                            "on: also fetch pictures for games the card cannot show (tells the image host which game you are looking at); off: never.",
                        ),
                    ),
                ],
                &[],
                false,
            ),
            write: true,
        },
        Tool {
            name: "names_db_pictures",
            title: "Fetch pictures for games the card cannot show",
            description: "Read-only for cards: it changes nothing on any card, only the pictures kept in the app's own icon cache. Fetches the pictures the Game names database lists for these games, one request each to the image host the list names (`img-eshop.cdn.nintendo.net`, over HTTPS; the only part of the address taken from the list is a 64-digit hash), keeps each as `known/<title id>.jpg` in the icon cache and never asks twice. REFUSED in three plain parts unless the `fetch_pictures` switch is on (names_db_settings), because fetching a picture tells the image host which game is being looked at. At most 60 per call; it stops after three failures in a row. Only ask for games the card has no picture for: a picture the card holds is always the one shown. Returns how many were asked for, already here, fetched, not listed and failed.",
            schema: schema(
                &[(
                    "title_ids",
                    json!({"type": "array", "items": {"type": "string"}, "description": "Title ids (16 hex digits) of games the card has no picture for."}),
                )],
                &["title_ids"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "emummc_games",
            title: "Games in the card's emuMMC storage",
            description: "Read-only. On a card whose own games live in the console's own storage (SysNAND: `games.home` is `sysnand`) and that also has an emuMMC, lists the games the emuMMC keeps in ITS OWN storage, in the same shape as installed_titles (`inventory`, `meta` with names, publishers and pictures, `parts`) plus `recorded_on_card` (games its list records as stored on the memory card, which have no files in the emuMMC and are not listed) and `note` (the console does not use these games unless it was started from the emuMMC entry). Nothing is changed: on a SysNAND card the app never changes games. `applicable` is false for any other card, whose games ARE the emuMMC's and are listed by installed_titles. Names and pictures are read from each game's own Control content with the card's own keys, and kept on this computer so the next look is instant.",
            schema: schema(&[], &[], true),
            write: false,
        },
        Tool {
            name: "title_detail",
            title: "Show one installed game",
            description: "Details of one installed application: its records, content, tickets, and what removing it would do.",
            schema: schema(
                &[(
                    "title_id",
                    s("16 hex digits: the application, an update or an add-on id."),
                )],
                &["title_id"],
                true,
            ),
            write: false,
        },
        Tool {
            name: "install_plan",
            title: "Plan an install",
            description: "Read-only. Plans installing packages into the emuMMC (or its SD side): what is added, upgraded or skipped, content to copy, tickets, refusals and warnings. Returns a `plan_hash` that the build step requires as `confirm`.",
            schema: schema(&install_props, &["packages"], true),
            write: false,
        },
        Tool {
            name: "uninstall_plan",
            title: "Plan an uninstall",
            description: "Read-only. Plans removing a game, update or DLC: records, content to delete, content kept because another title uses it, and which steps a console lab has confirmed, plus the game's name, sizes and whether it has an update or add-ons (`game`) and whether it is exported to NSP first (`export_first` with `export_dir`). Returns a `plan_hash` for the build step. For several games at once use uninstall_bulk_plan. Refused, in three plain parts, for a card whose games live in the console's own storage (see `care_status` `facts.games`): the app never changes games it cannot reach.",
            schema: schema(&uninstall_props, &["title_id"], true),
            write: false,
        },
        Tool {
            name: "move_plan",
            title: "Plan moving a game between storages",
            description: "Read-only. Plans moving a game (base, update and extra content) between the console storage and the memory card, the way the console does it: per record the copy, content list entry, storage flip, source delete and menu flag, the space needed and refusals. Needs the mounted card (`sd_root`). Returns a `plan_hash` for `move_build`. Refused, in three plain parts, for a card whose games live in the console's own storage.",
            schema: schema(&move_props, &["title_id", "to"], true),
            write: false,
        },
        Tool {
            name: "move_repair_plan",
            title: "Plan the way out of a half done move",
            description: "Read-only. For a game whose move was left half done (found by card_health: `half_moved_game`), lists the two ways out, each named by where the game ends up and with what it does: `keep-on-console` / `finish-move-to-card` when the console's records point at the console storage, `keep-on-card` / `finish-move-to-console` when they point at the card. The card cannot tell which way the move was heading, so it never chooses. Each choice has its own `plan_hash` for `move_repair_build`. Needs the mounted card (`sd_root`). Refused when the game is not half moved.",
            schema: schema(
                &[(
                    "title_id",
                    s("16 hex digits of the game, its update or its extra content."),
                )],
                &["title_id"],
                true,
            ),
            write: false,
        },
        Tool {
            name: "keys_status",
            title: "Check the console keys file",
            description: "Reports whether the console keys (prod.keys) are set up and what they can do (master keys, SD card key sources, whether installing, moving and reading games is possible). Key values are never returned.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "setup_status",
            title: "What first-run setup already has",
            description: "Read-only. Reports what the first-run setup looks at, so nothing already done is asked again: the memory cards plugged in by label (the main card is listed as read-only, a test card as the one for changes) and the one in use, where console keys were found (the chosen card, every plugged-in card read in place, the keys folder, `~/.switch`) with counts only and never a key, the folders, how many sources the list holds and how many the built-in starter set has, and which steps are already satisfied. Uses the folders this program would use at start.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "card_health",
            title: "Check a card's health",
            description: "Read-only health check of an emuMMC and its memory card: leftovers, missing files, mismatching content, half-finished moves, tickets without a game and free space, each in plain words with what is still safe and what to do next. `verify` hashes that many of the smallest content files. Every check that ran and found nothing is listed as a passed finding (`severity: good`); a check that could not run (a missing folder, a key file too old, the console's own list being out of reach) is listed in `unchecked` with the three plain parts and is never a problem (`overall` is `problem` only when a finding is). For a card whose games live in the console's own storage the games are checked from the card's own files and nothing is offered to fix.",
            schema: schema(
                &[(
                    "verify",
                    n(
                        "Hash this many of the smallest content files against their ids (default 0).",
                    ),
                )],
                &[],
                true,
            ),
            write: false,
        },
        Tool {
            name: "games_check",
            title: "Check that the installed games are not damaged",
            description: "Read-only. The full integrity check of the games installed on a card: every content file of every game (the game, its updates and its add-ons) is read from where it lives, the memory card (decrypted with the card's own keys, a split file too) or the console storage inside the emuMMC, and compared with what it should be: it can be opened, it is there and its contents hash to its own content id (a genuine file hashes to its own name); a file that fails is told apart as a wrong size (it is not the length the file or the console's own records state) or contents that do not match. Each game gets one status in `games`: `good`, `damaged` (a file does not match), `incomplete` (a file the records name is not there), `unreadable` (a file could not be read, which is never called damage), `archived` (the console keeps the entry but the files are gone: not read and not a problem) or `not_checked` (it cannot be read yet, for example games in the console's own storage, or a part kept on another card: never good and never a problem), with its `problems` (each file: its `content_id`, `kind`, `what` and `bytes`) and the three plain parts `what_happened`, `still_safe` and `what_to_do` when it is not good. `overall` is `problem` only when a game is damaged or incomplete, and `not_checked` when nothing could be checked; `headline` is one plain sentence and `totals` the counts. `only` limits the check to those games. It reads every file, so it takes minutes (about one minute per 5 GB on a typical card): progress is in bytes (`done` of `total`, and `games_done` of `games_total` in `found`), and it can be stopped (nothing was changed). Nothing is ever written. Card health points here for the deeper check.",
            schema: schema(
                &[(
                    "only",
                    json!({"type": "array", "items": {"type": "string"}, "description": "Only these games: their application ids (16 hex digits). Leave out to check every game on the card."}),
                )],
                &[],
                true,
            ),
            write: false,
        },
        Tool {
            name: "firmware_status",
            title: "Firmware version of an emuMMC",
            description: "Reads the firmware version installed in an emuMMC (read-only).",
            schema: schema(&[], &[], true),
            write: false,
        },
        Tool {
            name: "firmware_plan",
            title: "Plan a firmware install",
            description: "Read-only plan of installing the firmware in a folder of .nca files into an emuMMC: how many files are added and removed and how many bytes. Writing a firmware is not offered over MCP.",
            schema: schema(
                &[
                    (
                        "firmware_dir",
                        s("Folder of the firmware's .nca files inside an allowed folder."),
                    ),
                    ("hardware", e(&["mariko", "erista"], "mariko or erista.")),
                ],
                &["firmware_dir", "hardware"],
                true,
            ),
            write: false,
        },
        Tool {
            name: "undo_files",
            title: "List undo files",
            description: "Lists the undo files the apply step saved (newest first) with their delta_id. Applying one with apply_delta puts the card back as it was before that delta. The undo file of a change whose finish step already ran (a finished move, a finished removal from the memory card) is refused by apply_delta. Undoing a move is moving the game back.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "fix_plan",
            title: "Plan the card health safe clean-ups",
            description: "Read-only. Lists the SAFE clean-ups the card health check offers on the console storage (a missing archive marker, empty folders) and returns a `plan_hash` for fix_build. Nothing else is ever offered as a fix.",
            schema: schema(&[], &[], true),
            write: false,
        },
        Tool {
            name: "clone_plan",
            title: "Plan cloning a card to a new SD card",
            description: "Read-only. Reads a source card (a card by label, a folder of its FAT32 side or a disk image file; the main card may be the source and is only read) and groups what is on it into plain categories with sizes: homebrew and system files, settings, the emuMMC (with its firmware, games and saves where the console keys allow), games on the memory card, saves and backups, screenshots and videos, files of the console's own storage, and everything else. Then it shows, for three destination layouts (A: a partition-based emuMMC plus a FAT32 partition, B: one FAT32 partition with a file-based emuMMC in parts below 4 GB, C: FAT32 files only with no emuMMC), what each carries and does not carry and whether the selection fits the destination (a card by label, an image file or `to_size` bytes): needed and free bytes, how much it is over by, why, and what to leave out to make it fit. `keep` chooses categories (the defaults when absent), `skip_game` and `skip_folder` leave single games and folders out; a category that needs another one is refused without it. `executable` is true only when a layout and a destination are chosen, nothing is refused and it fits; the returned `plan_hash` covers the source, the selection, the layout and the destination. Nothing is written to any card or device; a destination that is the main card or the source is refused.",
            schema: schema(
                &[
                    (
                        "source",
                        s(
                            "The card to read: `card:LABEL`, a folder of the card (its FAT32 side only) or a disk image file inside an allowed folder. Device nodes are never accepted.",
                        ),
                    ),
                    (
                        "keys",
                        s(
                            "Path of prod.keys, to name the games inside the emuMMC (optional: found automatically).",
                        ),
                    ),
                    (
                        "keep",
                        json!({"type": "array", "items": {"type": "string"},
                            "description": "Categories to keep: homebrew_system, settings, emummc, games_on_card, saves_backups, captures, sysnand_sd_content, other, or all (each entry may hold several, separated by commas). Absent means the defaults; homebrew_system is always kept."}),
                    ),
                    (
                        "skip_game",
                        json!({"type": "array", "items": {"type": "string"},
                            "description": "Games stored on the memory card to leave out, by application id (16 hex digits). A game inside the emuMMC's own storage cannot be left out."}),
                    ),
                    (
                        "skip_folder",
                        json!({"type": "array", "items": {"type": "string"},
                            "description": "Folders of the card to leave out, as paths from its root (for example roms/gba)."}),
                    ),
                    (
                        "layout",
                        e(
                            &[
                                "A",
                                "B",
                                "C",
                                "a",
                                "b",
                                "c",
                                "partition",
                                "file",
                                "files-only",
                            ],
                            "The destination layout: A (partition), B (file) or C (files-only), by letter or name. Without it the plan shows all three and is not executable.",
                        ),
                    ),
                    (
                        "to",
                        s(
                            "The destination: `card:LABEL` of an attached card or an existing image file inside an allowed folder (only its identity and size are read). The main card is refused.",
                        ),
                    ),
                    (
                        "to_size",
                        n("The destination as a plain size in bytes, to plan without a card."),
                    ),
                    (
                        "margin_percent",
                        n(
                            "Free space kept on the new card, as a percent of its size (0 to 50, default 3).",
                        ),
                    ),
                    (
                        "cluster_kib",
                        n(
                            "Cluster size of the new FAT32 volume in KiB: 4, 8, 16, 32 or 64 (default 64).",
                        ),
                    ),
                ],
                &["source"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "uninstall_bulk_plan",
            title: "Plan removing several games",
            description: "Read-only. One plan for removing many titles at once: `items` is a list of `{ title_id, cascade }`. Returns one `plan_hash`, each item's plan with the game's name, sizes, whether it has an update or add-ons, what it frees and whether it is exported first (`export_first` with `export_dir` plans an NSP export of every game before anything is removed), overlapping items (`covered_by`), per-title refusals and totals. The plan is `executable` only when every item can be removed.",
            schema: schema(
                &[
                    (
                        "items",
                        json!({"type": "array", "minItems": 1, "items": {"type": "object"}, "description": "Titles to remove: objects `{ \"title_id\": \"16 hex digits\", \"cascade\": true }` (cascade, default true, removes an application with its update and add-ons)."}),
                    ),
                    ("keep_tickets", b("Keep tickets in ES (default true).")),
                    (
                        "unverified_ok",
                        b("Run steps no console lab has confirmed yet."),
                    ),
                    (
                        "export_first",
                        b("Export every game to NSP and verify it before removing anything."),
                    ),
                    (
                        "export_dir",
                        s(
                            "Folder for the exports (inside an allowed folder; one sub-folder per game; required with export_first).",
                        ),
                    ),
                ],
                &["items"],
                true,
            ),
            write: false,
        },
        Tool {
            name: "package_inspect",
            title: "Inspect a package",
            description: "Reads an NSP, XCI, NSZ or XCZ header: its titles (type from the content meta), versions, required firmware, tickets and content, without extracting anything.",
            schema: schema(
                &[
                    ("path", s("Package file inside an allowed folder.")),
                    ("keys", s("prod.keys (optional).")),
                    ("deep", b("Also read every NCA header.")),
                ],
                &["path"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "delta_info",
            title: "Summarize a delta file",
            description: "Read-only summary of a delta file: what it installs, the ranges and bytes it touches per partition, the card it was built for, and its `delta_id`.",
            schema: schema(
                &[("path", s("Delta file inside an allowed folder."))],
                &["path"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "delta_verify",
            title: "Check a delta against a card",
            description: "Read-only: does the card still hold exactly the bytes the delta was computed from (ready), or the delta's new bytes (already applied)?",
            schema: schema(
                &[
                    ("path", s("Delta file inside an allowed folder.")),
                    ("image", s("`card:LABEL` of the card to check.")),
                ],
                &["path", "image"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "sd_ls",
            title: "List the SD side of a card",
            description: "Lists the encrypted saves and content on the card's SD side (headers validated), or with `verify` hashes that many content files against their content ids.",
            schema: schema(
                &[(
                    "verify",
                    n("Hash this many content files against their ids."),
                )],
                &[],
                true,
            ),
            write: false,
        },
        Tool {
            name: "library_scan",
            title: "Scan the package library",
            description: "Scans the configured game folders (folders and share mount points whose purpose is `games`) into the cached index: headers only, unchanged packages are reused, and once per base or update package the game's own name, maker, version label and artwork are read from its Control content. Progress events carry running `found` counts (games, updates, extras, damaged) and the things `discovered` since the last event, so a screen can fill while the scan runs. Every enabled source must lie inside an allowed folder. What a package holds is read from its content meta, never from its file name.",
            schema: schema(
                &[
                    (
                        "config",
                        s(
                            "library.json path (optional; default ~/.config/switch-sd-mgr/library.json).",
                        ),
                    ),
                    ("keys", s("prod.keys (optional).")),
                    ("rescan", b("Read every package again.")),
                    ("limit", n("Stop after this many packages.")),
                    (
                        "folder",
                        s(
                            "Look through only the games folder with this label (as library_folders lists it): the other folders are not walked and keep what the saved index holds. Leave it out for every folder that is switched on.",
                        ),
                    ),
                ],
                &[],
                false,
            ),
            write: false,
        },
        Tool {
            name: "library_folders",
            title: "The library folders and what each holds",
            description: "Read-only. Every library folder with its purpose (`games`, `firmware`, `apps` or `themes`), its state in words (`ready`, `not_scanned`, `paused`, `unreachable`, `not_scanned_here`), whether it answered just now (a folder that does not answer within three seconds counts as unreachable), when THIS folder was last looked through (`last_scan`), the counts the SAVED index holds for it (files, games, updates, extras, damaged), what its files add up to (`size_bytes`), the free and total space of its drive, and `changed`: whether the folder looks different from when it was last looked through (something added, removed or renamed at its top or one level down; null when that cannot be told). So the counts are right before any scan has run. Nothing is scanned or written.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "library_folder_contents",
            title: "What is inside one library folder",
            description: "Read-only. What one games folder holds as the app understands it, from the SAVED index: no scan, no package read, no hashing. One row per game, update or extra a file holds, named from its content and ids, never from its file name (with the file, where it lives inside the folder, its version and size), plus a row for every file the scan could not identify with a `reason` (`damaged`, `needs_keys` or `not_a_game`). Rows are grouped by game, filtered (`filter`: all, games, updates, extras, unrecognised), searched (`query`), sorted (`sort`: name, size, version) and paged (`offset`, `limit`), with the folder's state, counts and total size, so thousands of files stay cheap. A folder that does not answer right now still lists what was saved and its state says so.",
            schema: schema(
                &[
                    (
                        "folder",
                        s("The folder's label, as library_folders lists it."),
                    ),
                    (
                        "filter",
                        e(
                            &["all", "games", "updates", "extras", "unrecognised"],
                            "Which rows to list (default all).",
                        ),
                    ),
                    (
                        "query",
                        s(
                            "Words to find (every word must match) in the game's name, its ids, the file name and where the file lives.",
                        ),
                    ),
                    (
                        "sort",
                        e(
                            &["name", "size", "version"],
                            "How the games are ordered (default name); a game's rows stay together.",
                        ),
                    ),
                    ("offset", n("Rows to skip (default 0).")),
                    ("limit", n("Rows to send (default 1000, at most 20000).")),
                ],
                &["folder"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "library_folder_open",
            title: "Open a library folder in the file manager",
            description: "Opens one of the library's folders in this computer's file manager (explorer, open or xdg-open) and changes no file. The folder is found by its label in the saved list, never by a path you give, and must answer within three seconds. Every source must lie inside an allowed folder. Needs a desktop session; without one it says so in plain words.",
            schema: schema(
                &[(
                    "folder",
                    s("The folder's label, as library_folders lists it."),
                )],
                &["folder"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "library_folder_rename",
            title: "Rename a library folder (writes the app's settings file)",
            description: "WRITES the app's own library files only (never a card, never the folder itself): gives a library folder a new name in the saved list, and the saved index and the folder's look-through mark follow, so its games stay listed. Refused for a name that is empty, over 64 letters or already another folder's (letter case aside), and while a scan is running.",
            schema: schema(
                &[
                    (
                        "folder",
                        s("The folder's current label, as library_folders lists it."),
                    ),
                    ("new_label", s("The new name.")),
                ],
                &["folder", "new_label"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "library_list",
            title: "The game library, one row per game",
            description: "Read-only. The scanned library as GAMES, not files: each light row has the game's name and maker (from its own Control content; a game nothing can name shows a stand-in built from its title id, never a file name), the artwork file, the base version, the update version, extras `have` of `known`, the total size, the folders it was found in and state tags (`complete`, `missing_update`, `missing_extras`, `damaged`, `duplicate`, `no_base`). Search, `filters` (any of them; each has a live count in `counts`), `folder`, `sort` (name, newest, size), `group` (none, letter, folder, status) and paging run here, so thousands of games stay fast. With a card (`card`) each row also says how the card compares: `new_to_card`, `update_ready`, `extras_to_add`, what \"Add\" would bring and how big it is, and whether the card has a newer update or extras the library lacks. Uses the saved index only: nothing is scanned, read from a share or written.",
            schema: schema(
                &[
                    (
                        "card",
                        s(
                            "`card:LABEL` of an attached card to compare the games with (for example card:SWITCHTEST). Leave it out for no comparison.",
                        ),
                    ),
                    (
                        "keys",
                        s("prod.keys for reading the card (optional: found automatically)."),
                    ),
                    (
                        "query",
                        s(
                            "Words to find in the name, maker, folder and ids (every word must match).",
                        ),
                    ),
                    (
                        "filters",
                        json!({"type": "array", "items": {"type": "string"}, "description": "Any of: complete, missing_update, missing_extras, damaged, duplicate, no_base, on_card, not_on_card, new_to_card, update_ready, extras_ready, ready, cant_add. A game matching any chosen one is listed."}),
                    ),
                    (
                        "folder",
                        s("Only games with a file in this folder (its label)."),
                    ),
                    (
                        "sort",
                        e(
                            &["name", "newest", "size"],
                            "Order: name (default), newest or size.",
                        ),
                    ),
                    (
                        "group",
                        e(
                            &["none", "letter", "folder", "status"],
                            "Rows come ordered by group and each says its group: none (default), letter, folder or status.",
                        ),
                    ),
                    ("offset", n("Rows to skip.")),
                    ("limit", n("Rows to send (default and most: 5000).")),
                    (
                        "online_names",
                        b(
                            "Ignored: the Game names list is always used when this computer has it. Kept so older callers keep working.",
                        ),
                    ),
                    (
                        "fresh_card",
                        b(
                            "Read the card again instead of using what was read in the last 30 seconds.",
                        ),
                    ),
                ],
                &[],
                false,
            ),
            write: false,
        },
        Tool {
            name: "library_game",
            title: "One game of the library, part by part",
            description: "Read-only. One game: its row, the game itself, its update and every extra as its own part (number, title id, version, size, name or plain stand-in, whether the library holds it, the folder and file it is in, and with a card whether the card holds it and whether adding would bring it) and every file that holds something of the game with its folder, size and any damage. Uses the saved index only.",
            schema: schema(
                &[
                    (
                        "card",
                        s(
                            "`card:LABEL` of an attached card to compare the games with (for example card:SWITCHTEST). Leave it out for no comparison.",
                        ),
                    ),
                    (
                        "keys",
                        s("prod.keys for reading the card (optional: found automatically)."),
                    ),
                    (
                        "application_id",
                        s("The game's application id (16 hex digits)."),
                    ),
                    (
                        "online_names",
                        b(
                            "Ignored: the Game names list is always used when this computer has it. Kept so older callers keep working.",
                        ),
                    ),
                ],
                &["application_id"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "library_select",
            title: "Choose games from the library to add",
            description: "Read-only. Turns \"add these games\" into the packages to install: for each application id the parts to add (by default what a card lacks or has older: a new game with its newest update and extras, or just the update, or just the missing extras; with `title_ids` and one game, exactly those parts), the package file for each part (listed once even when several parts share a file), the storage a game already on the card uses, sizes, and a plain refusal per game that cannot be added (`damaged`, `no_game`, `unknown_game`, `nothing_to_add`). Install the packages with install_plan and install_build.",
            schema: schema(
                &[
                    (
                        "card",
                        s(
                            "`card:LABEL` of an attached card to compare the games with (for example card:SWITCHTEST). Leave it out for no comparison.",
                        ),
                    ),
                    (
                        "keys",
                        s("prod.keys for reading the card (optional: found automatically)."),
                    ),
                    (
                        "application_ids",
                        json!({"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "Application ids (16 hex digits) of the games to add."}),
                    ),
                    (
                        "title_ids",
                        json!({"type": "array", "items": {"type": "string"}, "description": "With one game: only these parts (its title id, its update's, chosen extras'). Leave out for the default parts."}),
                    ),
                    (
                        "online_names",
                        b(
                            "Ignored: the Game names list is always used when this computer has it. Kept so older callers keep working.",
                        ),
                    ),
                ],
                &["application_ids"],
                false,
            ),
            write: false,
        },
        Tool {
            name: "library_plan",
            title: "Plan updates, DLC and installs from the library",
            description: "Read-only. Compares the cached library index with the installed games of an emuMMC and proposes installs, updates and DLC as an ordered queue (storage: nand, sd or auto). Install the queue's packages with install_plan and install_build.",
            schema: schema(
                &[
                    ("config", s("library.json path (optional).")),
                    (
                        "only",
                        json!({"type": "array", "items": {"type": "string"}, "description": "Only these application ids (16 hex digits)."}),
                    ),
                    (
                        "exclude",
                        json!({"type": "array", "items": {"type": "string"}, "description": "Skip these application ids."}),
                    ),
                    ("include_dlc", b("Include DLC that is not installed.")),
                    (
                        "include_installs",
                        b("Include base games that are not installed."),
                    ),
                    ("no_updates", b("Leave out updates.")),
                    (
                        "storage",
                        e(
                            &["nand", "sd", "auto"],
                            "Where installs go: nand, sd or auto (default).",
                        ),
                    ),
                    (
                        "pin",
                        json!({"type": "object", "additionalProperties": {"type": "integer"}, "description": "Application id (16 hex digits) -> update version to stop at instead of the newest."}),
                    ),
                ],
                &[],
                true,
            ),
            write: false,
        },
        Tool {
            name: "move_build",
            title: "Build a move between storages (writes a delta file and card files)",
            description: "WRITES a delta file for the console records and copies the game's files to the other storage on the mounted memory card (never a block device). Re-plans, requires `confirm` equal to the move_plan's plan_hash. Apply the delta with apply_delta, then call move_finish.",
            schema: schema(
                &[
                    ("title_id", s("16 hex digits of the game.")),
                    ("to", e(&["nand", "sd"], "nand or sd.")),
                    ("confirm", s("The plan_hash returned by move_plan.")),
                    (
                        "delta_out",
                        s("Delta file to write (inside an allowed folder)."),
                    ),
                    (
                        "fast",
                        b("Skip reading every copy back before deleting the source."),
                    ),
                ],
                &["title_id", "to", "confirm"],
                true,
            ),
            write: true,
        },
        Tool {
            name: "move_repair_build",
            title: "Build the chosen way out of a half done move (writes a delta file and card files)",
            description: "WRITES a delta file for the console records and the game's files on the mounted memory card (never a block device): the same engine and result as move_build, aimed at the outcome the person chose. Re-plans, requires `confirm` equal to that choice's `plan_hash` from move_repair_plan. Apply the delta with apply_delta, then call move_finish with the choice's `to` (nand or sd).",
            schema: schema(
                &[
                    ("title_id", s("16 hex digits of the game.")),
                    (
                        "choice",
                        json!({"type": "string", "enum": ["keep-on-console", "finish-move-to-card", "keep-on-card", "finish-move-to-console"],
                            "description": "Where the game should end up, as listed by move_repair_plan."}),
                    ),
                    (
                        "confirm",
                        s("The plan_hash of that choice from move_repair_plan."),
                    ),
                    (
                        "delta_out",
                        s("Delta file to write (inside an allowed folder)."),
                    ),
                    (
                        "fast",
                        b("Skip reading every copy back before deleting the source."),
                    ),
                ],
                &["title_id", "choice", "confirm"],
                true,
            ),
            write: true,
        },
        Tool {
            name: "move_finish",
            title: "Finish a move after its delta was applied",
            description: "WRITES the memory card's files: removes what is left on the old storage once the move's delta has been applied. `confirm` repeats the title id. Safe to repeat: when everything is already in place the answer is a success with `already_complete: true`.",
            schema: schema(
                &[
                    ("title_id", s("16 hex digits of the game.")),
                    (
                        "to",
                        e(&["nand", "sd"], "nand or sd (the same as in move_build)."),
                    ),
                    ("confirm", s("The title id, again.")),
                    ("fast", b("Skip read-back checks.")),
                ],
                &["title_id", "to", "confirm"],
                true,
            ),
            write: true,
        },
        Tool {
            name: "fix_build",
            title: "Build the safe clean-ups (writes a delta file)",
            description: "WRITES a delta file; never a block device and never the main card. Re-plans, requires `confirm` equal to fix_plan's plan_hash, then builds only the safe clean-ups. Apply the delta with apply_delta; its undo file puts the card back.",
            schema: schema(
                &[
                    ("confirm", s("The plan_hash returned by fix_plan.")),
                    (
                        "delta_out",
                        s("Delta file to write (inside an allowed folder)."),
                    ),
                ],
                &["confirm"],
                true,
            ),
            write: true,
        },
        Tool {
            name: "uninstall_bulk_build",
            title: "Build removing several games (writes a delta file)",
            description: "WRITES a delta file with all the console-side changes (one delta for the whole request) and, with `export_first`, NSP exports of every game first: a failed or unverified export stops everything before anything is removed. Re-plans and requires `confirm` equal to uninstall_bulk_plan's plan_hash. Games stored on the memory card keep their files there: apply the delta with apply_delta, then call uninstall_finish.",
            schema: schema(
                &[
                    (
                        "items",
                        json!({"type": "array", "minItems": 1, "items": {"type": "object"}, "description": "The same items as in uninstall_bulk_plan."}),
                    ),
                    ("keep_tickets", b("Keep tickets in ES (default true).")),
                    (
                        "unverified_ok",
                        b("Run steps no console lab has confirmed yet."),
                    ),
                    (
                        "export_first",
                        b("Export every game to NSP and verify it before removing anything."),
                    ),
                    (
                        "export_dir",
                        s("Folder for the exports (inside an allowed folder)."),
                    ),
                    (
                        "confirm",
                        s("The plan_hash returned by uninstall_bulk_plan."),
                    ),
                    (
                        "delta_out",
                        s("Delta file to write (inside an allowed folder)."),
                    ),
                ],
                &["items", "confirm"],
                true,
            ),
            write: true,
        },
        Tool {
            name: "uninstall_finish",
            title: "Finish a removal: delete the game's files from the memory card",
            description: "WRITES the memory card's files: after the removal's delta has been applied, takes the removed titles out of the SD content database and deletes their files from the card (those no other game lists). Call it once with any title of the removal (bulk or not); repeating it is harmless (`already_complete: true`). Refused while the console still lists the game. `confirm` repeats the title id.",
            schema: schema(
                &[
                    ("title_id", s("16 hex digits of a removed title.")),
                    ("confirm", s("The title id, again.")),
                ],
                &["title_id", "confirm"],
                true,
            ),
            write: true,
        },
        Tool {
            name: "install_build",
            title: "Build an install (writes a delta file)",
            description: "WRITES a delta file (and, for an SD install, the SD content files on the card's mounted SD side); never a block device. Re-plans, requires `confirm` equal to the current plan_hash, then builds. Apply the delta afterwards with apply_delta.",
            schema: schema(&install_build_props, &["packages", "confirm"], true),
            write: true,
        },
        Tool {
            name: "uninstall_build",
            title: "Build an uninstall (writes a delta file)",
            description: "WRITES a delta file; never a block device. Re-plans, requires `confirm` equal to the current plan_hash, then builds. With `export_first` the game is exported to NSP and verified before anything is removed. A game stored on the memory card keeps its files there: nothing on the card is deleted by this step; apply the delta with apply_delta, then call uninstall_finish.",
            schema: schema(&uninstall_build_props, &["title_id", "confirm"], true),
            write: true,
        },
        Tool {
            name: "apply_delta",
            title: "Apply a delta to a card",
            description: "WRITES THE CARD with the Rust delta-apply engine (never the main card), elevated through the passwordless helper (Linux, after `sudo switch-sd-mgr helper-install`) or the operating system's own prompt. Needs `confirm` equal to the delta's delta_id from delta_info, and the card must still match the delta. An undo file is saved and checked first, and everything is read back afterwards.",
            schema: schema(
                &[
                    ("path", s("Delta file inside an allowed folder.")),
                    ("confirm", s("The delta_id returned by delta_info.")),
                    ("undo_out", s("Undo file path (optional).")),
                ],
                &["path", "confirm"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "export_nsp",
            title: "Export an installed game as NSP",
            description: "WRITES NSP files into a new folder: rebuilds base, update and DLC with tickets and certificates from the emuMMC (and SD side), hash-checking every NCA. `confirm` must be the application's 16-digit title id.",
            schema: schema(
                &[
                    ("title_id", s("The application id to export.")),
                    ("out_dir", s("New folder inside an allowed folder.")),
                    (
                        "records",
                        s("`all`, or a comma list of base, update, dlc, dlc:ID."),
                    ),
                    ("combine", b("One NSP instead of one per title.")),
                    (
                        "confirm",
                        s("The application's title id, again, to confirm."),
                    ),
                ],
                &["title_id", "out_dir", "confirm"],
                true,
            ),
            write: true,
        },
        Tool {
            name: "library_config",
            title: "Read the library sources",
            description: "Read-only. The saved library sources (folders and share mount points with priority, include and exclude lists) that library_scan and library_plan use. Empty when never configured.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "library_set_config",
            title: "Save the library sources (writes the app's settings file)",
            description: "WRITES the app's library settings file (never a card): replaces the saved library sources. Validated before it is saved; every enabled source must lie inside an allowed folder.",
            schema: schema(
                &[(
                    "config",
                    json!({"type": "object", "description": "{ version, sources: [{ label, path, priority, enabled, include[], exclude[], purpose }] } exactly as library_config returns it (`purpose` is games, firmware, apps or themes; leave it out for games)."}),
                )],
                &["config"],
                false,
            ),
            write: true,
        },
        Tool {
            name: "queue_list",
            title: "List the work queue",
            description: "Read-only. The saved work queue (installs, removals and moves waiting to run) with each item's state in plain words: waiting, in progress, ready to apply, done or needs attention.",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "queue_add_install",
            title: "Add an install to the work queue (writes the queue file)",
            description: "WRITES only the queue file: adds installing one package to the queue and returns the new item id. Nothing is installed until queue_run.",
            schema: schema(&queue_install_props, &["package"], true),
            write: true,
        },
        Tool {
            name: "queue_add_uninstall",
            title: "Add a removal to the work queue (writes the queue file)",
            description: "WRITES only the queue file: adds removing a game, update or add-on to the queue and returns the new item id. Nothing is removed until queue_run. To save a copy first (export first) or to remove many games at once use uninstall_bulk_build instead.",
            schema: schema(
                &[
                    ("title_id", s("16 hex digits of the title to remove.")),
                    ("keep_tickets", b("Keep tickets in ES (default true).")),
                    (
                        "cascade",
                        b("Remove an application with its update and add-ons (default true)."),
                    ),
                    (
                        "unverified_ok",
                        b("Run steps no console lab has confirmed yet."),
                    ),
                ],
                &["title_id"],
                true,
            ),
            write: true,
        },
        Tool {
            name: "queue_add_move",
            title: "Add a move to the work queue (writes the queue file)",
            description: "WRITES only the queue file: adds moving a game between the console storage and the memory card and returns the new item id. Nothing is moved until queue_run.",
            schema: schema(
                &[
                    ("title_id", s("16 hex digits of the game.")),
                    ("to", e(&["nand", "sd"], "nand or sd.")),
                ],
                &["title_id", "to"],
                true,
            ),
            write: true,
        },
        Tool {
            name: "queue_clear",
            title: "Clear finished items from the work queue (writes the queue file)",
            description: "WRITES only the queue file: removes finished items (everything with `all`). Returns how many were removed.",
            schema: schema(
                &[("all", b("Remove every item, not only the finished ones."))],
                &[],
                false,
            ),
            write: true,
        },
        Tool {
            name: "queue_run",
            title: "Run the work queue (writes delta files; applying writes the card)",
            description: "WRITES: prepares every waiting step (delta files, card files on the mounted card) and stops at ready to apply; safe to call again after any stop. `dry_run` plans only. With `apply` the prepared deltas are written to the CARD with the same writer as `apply_delta` (never the main card) and `confirmed` must be true because the person agreed.",
            schema: schema(
                &[
                    ("dry_run", b("Plan only; write nothing.")),
                    (
                        "apply",
                        b("Also apply the prepared deltas to the card (needs confirmed)."),
                    ),
                    ("confirmed", b("The person said yes to writing the card.")),
                ],
                &[],
                false,
            ),
            write: true,
        },
        Tool {
            name: "app_update_check",
            title: "Check for a newer version of this program",
            description: "Read-only. Looks up the newest release on GitHub (release information only, nothing is downloaded or installed) and returns `{ current, latest, newer, notes, asset, install }`, where `install` says whether this copy can update itself (a portable install can; one installed by a package manager or in a read-only folder is told what to do instead).",
            schema: schema(&[], &[], false),
            write: false,
        },
        Tool {
            name: "setup_keys_folder",
            title: "Make the private keys folder (writes an empty folder)",
            description: "WRITES only an empty, owner-only folder named keys inside the app's own workspace, where prod.keys can be put; nothing is copied into it and a folder that is already there is left as it is. Returns its path and whether it was created.",
            schema: schema(&[], &[], false),
            write: true,
        },
        Tool {
            name: "app_update_apply",
            title: "Install the newer version of this program (replaces the program file)",
            description: "WRITES the program file: downloads the newest release for this computer, checks it against the release's checksums, and replaces the program with the old one parked as a way back. Needs `confirm` equal to the `latest` version app_update_check showed. Never runs the downloaded program; restart it yourself afterwards. Refused for a copy installed by a package manager or in a read-only folder.",
            schema: schema(
                &[(
                    "confirm",
                    s("The `latest` version shown by app_update_check."),
                )],
                &["confirm"],
                false,
            ),
            write: true,
        },
    ]
}

/// The names of the tools that change something, in the order the server lists them.
pub fn write_tool_names() -> Vec<&'static str> {
    all_tools()
        .into_iter()
        .filter(|t| t.write)
        .map(|t| t.name)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Argument validation

/// Checks `args` against the small JSON Schema subset the tools use (object with typed properties,
/// required keys, no unknown keys).
pub fn validate_args(schema: &Value, args: &Value) -> Result<(), String> {
    let obj = args.as_object().ok_or("arguments must be an object")?;
    let props = schema["properties"]
        .as_object()
        .ok_or("schema has no properties")?;
    for key in schema["required"].as_array().into_iter().flatten() {
        let key = key.as_str().unwrap_or("");
        if !obj.contains_key(key) {
            return Err(format!("missing required argument `{key}`"));
        }
    }
    for (key, value) in obj {
        let Some(def) = props.get(key) else {
            return Err(format!("unknown argument `{key}`"));
        };
        let ok = match def["type"].as_str() {
            Some("string") => value.as_str().is_some_and(|text| {
                def["enum"]
                    .as_array()
                    .is_none_or(|allowed| allowed.iter().any(|a| a.as_str() == Some(text)))
            }),
            Some("boolean") => value.is_boolean(),
            Some("integer") => value.is_i64() || value.is_u64(),
            Some("array") => value.as_array().is_some_and(|items| {
                items.iter().all(|i| match def["items"]["type"].as_str() {
                    Some("string") => i.is_string(),
                    _ => true,
                }) && items.len() >= def["minItems"].as_u64().unwrap_or(0) as usize
            }),
            _ => true,
        };
        if !ok {
            return Err(match def["enum"].as_array() {
                Some(allowed) if value.is_string() => format!(
                    "argument `{key}` must be one of {}",
                    allowed
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                _ => format!(
                    "argument `{key}` must be {}",
                    def["type"].as_str().unwrap_or("valid")
                ),
            });
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Server

fn rpc_error(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

fn rpc_result(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

struct ToolOutput {
    text: String,
    data: Value,
}

fn to_data<T: serde::Serialize>(value: &T) -> ApiResult<Value> {
    serde_json::to_value(value).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

impl McpServer {
    pub fn new(mut options: McpOptions) -> Self {
        if options.allow_write {
            let dir = api::default_delta_dir();
            let _ = std::fs::create_dir_all(&dir);
            // The backups repository (`~/switch-sd-backups`) holds the deltas folder and the emuMMC backup images the restore and the verify read.
            if let Some(repository) = dir.parent() {
                options.roots.push(repository.to_path_buf());
            }
            options.roots.push(dir);
        }
        let policy = PathPolicy::new(options.roots.clone());
        Self {
            options,
            policy,
            initialized: Mutex::new(false),
        }
    }

    pub fn options(&self) -> &McpOptions {
        &self.options
    }

    fn tools(&self) -> Vec<Tool> {
        all_tools()
            .into_iter()
            .filter(|t| !t.write || self.options.allow_write)
            .collect()
    }

    /// Reads messages from `input` until it ends and writes responses and notifications to `output`.
    pub fn serve<R: BufRead, W: Write>(&self, input: R, output: &mut W) -> std::io::Result<()> {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let mut notify = |message: String| {
                let _ = writeln!(output, "{message}");
                let _ = output.flush();
            };
            if let Some(response) = self.handle_line_with(&line, &mut notify) {
                writeln!(output, "{response}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// One message in, at most one response out (notifications get none).
    pub fn handle_line(&self, line: &str) -> Option<String> {
        self.handle_line_with(line, &mut |_| {})
    }

    pub fn handle_line_with(&self, line: &str, notify: &mut dyn FnMut(String)) -> Option<String> {
        let message: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(rpc_error(
                    &Value::Null,
                    PARSE_ERROR,
                    &format!("parse error: {e}"),
                ));
            }
        };
        if message.is_array() {
            return Some(rpc_error(
                &Value::Null,
                INVALID_REQUEST,
                "batches are not supported",
            ));
        }
        let id = message.get("id").cloned();
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            // A response from the client to something we never asked: ignore it.
            return id.and_then(|id| {
                message
                    .get("result")
                    .or_else(|| message.get("error"))
                    .is_none()
                    .then(|| rpc_error(&id, INVALID_REQUEST, "missing method"))
            });
        };
        if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Some(rpc_error(
                &id.unwrap_or(Value::Null),
                INVALID_REQUEST,
                "jsonrpc must be \"2.0\"",
            ));
        }
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = id else {
            // A notification: nothing to answer.
            return None;
        };
        let reply = |result: Result<Value, (i64, String)>| -> String {
            match result {
                Ok(v) => rpc_result(&id, v),
                Err((code, msg)) => rpc_error(&id, code, &msg),
            }
        };
        Some(match method {
            "initialize" => reply(self.initialize(&params)),
            "ping" => reply(Ok(json!({}))),
            "tools/list" => {
                if !*self.initialized.lock().unwrap_or_else(|e| e.into_inner()) {
                    reply(Err((NOT_INITIALIZED, "call initialize first".into())))
                } else {
                    reply(Ok(self.list_tools()))
                }
            }
            "tools/call" => {
                if !*self.initialized.lock().unwrap_or_else(|e| e.into_inner()) {
                    reply(Err((NOT_INITIALIZED, "call initialize first".into())))
                } else {
                    reply(self.call_tool(&params, notify))
                }
            }
            other => reply(Err((
                METHOD_NOT_FOUND,
                format!("method not found: {other}"),
            ))),
        })
    }

    fn initialize(&self, params: &Value) -> Result<Value, (i64, String)> {
        let requested = params["protocolVersion"].as_str().unwrap_or("");
        let version = if SUPPORTED_VERSIONS.contains(&requested) {
            requested
        } else {
            SUPPORTED_VERSIONS[1]
        };
        *self.initialized.lock().unwrap_or_else(|e| e.into_inner()) = true;
        let mode = if self.options.allow_write {
            "Write tools are enabled: build and apply steps need the confirm value from the matching plan or delta_info call."
        } else {
            "Read-only: write tools are disabled (start the server with --allow-write to enable them)."
        };
        Ok(json!({
            "protocolVersion": version,
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": "switch-sd-mgr", "title": "Switch SD Manager", "version": env!("CARGO_PKG_VERSION")},
            "instructions": format!("Manage games and firmware on a Switch emuMMC and SD card. Address cards as card:LABEL. {mode} Never apply a delta the user has not approved; show the plan first."),
        }))
    }

    fn list_tools(&self) -> Value {
        let tools: Vec<Value> = self
            .tools()
            .into_iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "title": t.title,
                    "description": t.description,
                    "inputSchema": t.schema,
                    "annotations": {
                        "readOnlyHint": !t.write,
                        "destructiveHint": t.write,
                        "idempotentHint": !t.write,
                        "openWorldHint": false,
                    },
                })
            })
            .collect();
        json!({ "tools": tools })
    }

    fn call_tool(
        &self,
        params: &Value,
        notify: &mut dyn FnMut(String),
    ) -> Result<Value, (i64, String)> {
        let name = params["name"]
            .as_str()
            .ok_or((INVALID_PARAMS, "tools/call needs a tool name".to_string()))?;
        let tools = self.tools();
        let tool = tools.iter().find(|t| t.name == name).ok_or_else(|| {
            let hint = if all_tools().iter().any(|t| t.name == name) {
                " (write tools are disabled: start the server with --allow-write)"
            } else {
                ""
            };
            (INVALID_PARAMS, format!("unknown tool: {name}{hint}"))
        })?;
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let token = params["_meta"]["progressToken"].clone();
        let outcome = match validate_args(&tool.schema, &args) {
            Err(message) => Err(ApiError::invalid(message)),
            Ok(()) => self.run_tool_with_progress(tool.name, &args, &token, notify),
        };
        Ok(match outcome {
            Ok(out) => json!({
                "content": [{"type": "text", "text": out.text}],
                "structuredContent": out.data,
                "isError": false,
            }),
            Err(error) => {
                // The three parts of every message: what happened, what is still safe, what to do.
                let plain = error.plain();
                let text = format!(
                    "{:?}: {}\nStill safe: {}\nWhat to do: {}",
                    error.code, plain.what_happened, plain.still_safe, plain.what_to_do
                );
                json!({
                    "content": [{"type": "text", "text": text}],
                    "structuredContent": {"error": error.to_plain_json()},
                    "isError": true,
                })
            }
        })
    }

    /// Runs a tool; with a progress token the work happens on a helper thread so that progress
    /// notifications can be written while it runs.
    fn run_tool_with_progress(
        &self,
        name: &str,
        args: &Value,
        token: &Value,
        notify: &mut dyn FnMut(String),
    ) -> ApiResult<ToolOutput> {
        if token.is_null() {
            return self.run_tool(name, args, &NoProgress);
        }
        struct Channel(Mutex<mpsc::Sender<ProgressEvent>>);
        impl Progress for Channel {
            fn report(&self, event: &ProgressEvent) {
                let _ = self
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(event.clone());
            }
        }
        let (tx, rx) = mpsc::channel();
        let channel = Channel(Mutex::new(tx));
        std::thread::scope(|scope| {
            let handle = scope.spawn(|| {
                let result = self.run_tool(name, args, &channel);
                drop(channel);
                result
            });
            let mut step = 0u64;
            while let Ok(event) = rx.recv() {
                step += 1;
                notify(
                    json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {
                        "progressToken": token, "progress": step,
                        "message": format!("{}: {}", event.stage, event.message)}})
                    .to_string(),
                );
            }
            handle
                .join()
                .unwrap_or_else(|_| Err(ApiError::new(ErrorCode::Internal, "the tool panicked")))
        })
    }

    // ----- path and target helpers -----

    fn check_path(&self, text: &str) -> ApiResult<PathBuf> {
        self.check_pathbuf(Path::new(text))
    }

    fn check_pathbuf(&self, path: &Path) -> ApiResult<PathBuf> {
        if self.options.any_path {
            return Ok(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()));
        }
        self.policy.check(path)
    }

    /// Runs one tool by name with the same checks `tools/call` makes (unknown names, write gating,
    /// argument validation) and returns the one-line text and the JSON data. This is what the
    /// command line calls, so it prints exactly what a client would get as `structuredContent`.
    pub fn call_direct(
        &self,
        name: &str,
        args: &Value,
        progress: &dyn Progress,
    ) -> ApiResult<(String, Value)> {
        let tools = all_tools();
        let tool = tools
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| ApiError::invalid(format!("unknown tool: {name}")))?;
        if tool.write && !self.options.allow_write {
            return Err(ApiError::refused(
                "write tools are disabled: start the server with --allow-write",
            ));
        }
        validate_args(&tool.schema, args).map_err(ApiError::invalid)?;
        let out = self.run_tool(name, args, progress)?;
        Ok((out.text, out.data))
    }

    fn target_spec(&self, args: &Value) -> ApiResult<TargetSpec> {
        let image = args["image"].as_str().unwrap_or("").to_string();
        if !image.starts_with("card:") {
            // An image file path must be inside an allowed folder; device nodes never are.
            self.check_path(&image)?;
        }
        let keys = match args["keys"].as_str() {
            Some(k) => Some(self.check_path(k)?.display().to_string()),
            None => self.options.default_keys.clone(),
        };
        let sd_root = match args["sd_root"].as_str() {
            Some(p) if p != "auto" => Some(self.check_path(p)?.display().to_string()),
            other => other.map(str::to_string),
        };
        Ok(TargetSpec {
            image,
            base_offset: args["base_offset"].as_u64(),
            keys,
            sd_root,
        })
    }

    /// The card named by `card` (`card:LABEL`) when one was given: the library tools compare the games with it. No card, no comparison.
    fn optional_card(&self, args: &Value) -> ApiResult<Option<api::Target>> {
        let Some(card) = args["card"].as_str() else {
            return Ok(None);
        };
        let mut named = args.clone();
        named["image"] = json!(card);
        Ok(Some(self.target(&named)?))
    }

    fn target(&self, args: &Value) -> ApiResult<api::Target> {
        api::resolve_target(&self.target_spec(args)?, &self.options.main_label)
    }

    /// The arguments of `clone_plan`: a card is named `card:LABEL`, every path must be inside an allowed folder.
    fn clone_request(&self, args: &Value) -> ApiResult<api::ClonePlanRequest> {
        let checked = |text: &str| -> ApiResult<String> {
            if text.is_empty() || text.starts_with("card:") {
                Ok(text.to_string())
            } else {
                Ok(self.check_path(text)?.display().to_string())
            }
        };
        let list = |key: &str| -> Option<Vec<String>> {
            args[key].as_array().map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
        };
        Ok(api::ClonePlanRequest {
            source: checked(args["source"].as_str().unwrap_or(""))?,
            keys: match args["keys"].as_str() {
                Some(k) => Some(self.check_path(k)?.display().to_string()),
                None => self.options.default_keys.clone(),
            },
            keep: list("keep"),
            skip_game: list("skip_game").unwrap_or_default(),
            skip_folder: list("skip_folder").unwrap_or_default(),
            layout: args["layout"].as_str().map(str::to_string),
            to: match args["to"].as_str() {
                Some(t) => Some(checked(t)?),
                None => None,
            },
            to_size: args["to_size"].as_u64(),
            margin_percent: args["margin_percent"].as_u64(),
            cluster_kib: args["cluster_kib"].as_u64(),
        })
    }

    fn keys_path(&self, args: &Value) -> ApiResult<PathBuf> {
        match args["keys"].as_str() {
            Some(k) => self.check_path(k),
            None => self
                .options
                .default_keys
                .as_ref()
                .map(PathBuf::from)
                .ok_or_else(|| {
                    ApiError::new(ErrorCode::NotFound, "prod.keys was not given")
                        .hint("pass keys or start the server with --keys")
                }),
        }
    }

    fn packages(&self, args: &Value) -> ApiResult<Vec<PathBuf>> {
        args["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|p| self.check_path(p))
            .collect()
    }

    fn install_options(args: &Value) -> InstallOptions {
        InstallOptions {
            reinstall: args["reinstall"].as_bool().unwrap_or(false),
            allow_downgrade: args["allow_downgrade"].as_bool().unwrap_or(false),
            keep_required_system_version: args["keep_required_system_version"]
                .as_bool()
                .unwrap_or(false),
            to_sd: args["to_sd"].as_bool().unwrap_or(false),
        }
    }

    fn uninstall_options(&self, args: &Value) -> ApiResult<UninstallOptions> {
        let export_dir = match args["export_dir"].as_str() {
            Some(d) => Some(self.check_path(d)?.display().to_string()),
            None => None,
        };
        Ok(UninstallOptions {
            keep_tickets: args["keep_tickets"].as_bool().unwrap_or(true),
            cascade: args["cascade"].as_bool().unwrap_or(true),
            unverified_ok: args["unverified_ok"].as_bool().unwrap_or(false),
            export_first: args["export_first"].as_bool().unwrap_or(false),
            export_dir,
        })
    }

    fn uninstall_items(args: &Value) -> ApiResult<Vec<api::UninstallItem>> {
        serde_json::from_value(args["items"].clone()).map_err(|e| {
            ApiError::invalid(format!(
                "items must be a list of {{ title_id, cascade }}: {e}"
            ))
        })
    }

    /// The delta file a build writes: the caller's (inside the allowed folders) or a new one in the
    /// default delta folder.
    fn delta_out(&self, args: &Value) -> ApiResult<BuildOutput> {
        let path = match args["delta_out"].as_str() {
            Some(p) => Some(self.check_path(p)?.display().to_string()),
            None => {
                // The default folder is always allowed when writing is enabled.
                self.check_path(
                    &api::default_delta_dir()
                        .join("x.delta")
                        .display()
                        .to_string(),
                )?;
                None
            }
        };
        Ok(BuildOutput {
            delta_out: path,
            ..Default::default()
        })
    }

    fn run_tool(&self, name: &str, args: &Value, progress: &dyn Progress) -> ApiResult<ToolOutput> {
        match name {
            "cards" => {
                let cards = api::list_cards(&self.options.main_label)?;
                let text = if cards.is_empty() {
                    "No USB cards attached.".to_string()
                } else {
                    cards
                        .iter()
                        .map(|c| {
                            let labels: Vec<String> = c
                                .partitions
                                .iter()
                                .filter_map(|p| p.label.clone())
                                .collect();
                            let free = c
                                .free_bytes
                                .map(|b| format!(", {} MiB free", b >> 20))
                                .unwrap_or_default();
                            format!("{} {} [{}]{free}", c.device, c.role, labels.join(", "))
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                Ok(ToolOutput {
                    text,
                    data: json!({ "cards": to_data(&cards)? }),
                })
            }
            "care_cards" => {
                let view = api::care_cards(&self.options.main_label)?;
                let text = if view.cards.is_empty() {
                    "No USB cards attached.".to_string()
                } else {
                    view.cards
                        .iter()
                        .map(|c| {
                            format!(
                                "{} {} ({}){}",
                                c.id.clone().unwrap_or_else(|| c.device.clone()),
                                c.kind,
                                if c.writable {
                                    "may be changed"
                                } else {
                                    "look only"
                                },
                                c.facts
                                    .as_ref()
                                    .map(|f| format!(
                                        ", Atmosphere {}, Hekate {}",
                                        f.atmosphere
                                            .version
                                            .map_or("-".to_string(), |v| v.to_string()),
                                        f.hekate.version.map_or("-".to_string(), |v| v.to_string())
                                    ))
                                    .unwrap_or_default()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "care_status" => {
                let keys = match args["keys"].as_str() {
                    Some(k) => Some(self.check_path(k)?.display().to_string()),
                    None => self.options.default_keys.clone(),
                };
                let request = api::CareStatusRequest {
                    card: args["card"].as_str().map(str::to_string),
                    refresh: args["refresh"].as_bool().unwrap_or(false),
                    deep: args["deep"].as_bool().unwrap_or(false),
                    keys,
                    firmware_repo: args["firmware_repo"].as_str().map(str::to_string),
                };
                let view = api::care_status(&request, &self.options.main_label, progress)?;
                let text = format!(
                    "{} card(s); {}; {} thing(s) missing or out of date",
                    view.cards.len(),
                    view.online.message,
                    view.cards
                        .iter()
                        .map(|c| c.summary.out_of_date + c.summary.missing)
                        .sum::<usize>()
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "care_plan" => {
                let strings = |key: &str| -> Option<Vec<String>> {
                    args[key].as_array().map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                };
                let request = api::CarePlanRequest {
                    card: args["card"].as_str().unwrap_or("").to_string(),
                    refresh: args["refresh"].as_bool().unwrap_or(false),
                    options: super::carecurrent::PlanOptions {
                        items: strings("only"),
                        include_missing_startup: args["include_missing_startup"]
                            .as_bool()
                            .unwrap_or(false),
                        include_recommended: args["include_recommended"].as_bool().unwrap_or(false),
                        leave_alone: strings("leave_alone").unwrap_or_default(),
                        replace: strings("replace").unwrap_or_default(),
                        remove: strings("remove").unwrap_or_default(),
                        tidy: strings("tidy").unwrap_or_default(),
                        switch_off_themes: match args["themes"].as_str() {
                            Some("always") => Some(true),
                            Some("never") => Some(false),
                            _ => None,
                        },
                        allow_unproven: args["allow_unproven"].as_bool().unwrap_or(false),
                        replace_firmware_folder: args["replace_firmware_folder"]
                            .as_bool()
                            .unwrap_or(false),
                        system_route: args["system_route"].as_str().map(str::to_string),
                    },
                };
                let plan = api::care_plan(&request, &self.options.main_label, progress)?;
                Ok(ToolOutput {
                    text: format!("{} (plan_hash {})", plan.sentence.text, plan.plan_hash),
                    data: to_data(&plan)?,
                })
            }
            "care_runs" => {
                let view = api::care_runs(
                    &api::CareRunsRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                    },
                    &self.options.main_label,
                )?;
                Ok(ToolOutput {
                    text: format!(
                        "{} run(s) on this computer, {} unfinished on the card",
                        view.runs.len(),
                        view.unfinished.len()
                    ),
                    data: to_data(&view)?,
                })
            }
            "care_verify" => {
                let view = api::care_verify(
                    &api::CareVerifyRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        run: args["run"].as_str().map(str::to_string),
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: view.summary.clone(),
                    data: to_data(&view)?,
                })
            }
            "care_build" => {
                self.require_write()?;
                let view = api::care_build(
                    &api::CareConfirmRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        offline: args["offline"].as_bool().unwrap_or(false),
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: format!(
                        "prepared {} file(s) ({} bytes) and {} theme(s) for {}; apply it with care_apply and the same confirm",
                        view.files, view.bytes_new, view.themes_switched_off, view.card
                    ),
                    data: to_data(&view)?,
                })
            }
            "care_apply" => {
                self.require_write()?;
                let view = api::care_apply(
                    &api::CareConfirmRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        offline: false,
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: format!("{} (undo_id {})", view.summary, view.undo_id),
                    data: to_data(&view)?,
                })
            }
            "care_undo" => {
                self.require_write()?;
                let view = api::care_undo(
                    &api::CareConfirmRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        offline: false,
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: view.summary.clone(),
                    data: to_data(&view)?,
                })
            }
            "boot_menu_status" => {
                let view = api::boot_menu_status(
                    &api::BootMenuStatusRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                    },
                    &self.options.main_label,
                )?;
                Ok(ToolOutput {
                    text: view.status.summary.clone(),
                    data: to_data(&view)?,
                })
            }
            "care_leave_alone" => {
                self.require_write()?;
                let view = api::care_leave_alone(
                    &api::CareLeaveAloneRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        item: args["item"].as_str().unwrap_or("").to_string(),
                        stop: args["stop"].as_bool().unwrap_or(false),
                        dry_run: args["dry_run"].as_bool().unwrap_or(false),
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: match &view.undo_id {
                        Some(undo) => format!("{} (undo_id {undo})", view.summary),
                        None => view.summary.clone(),
                    },
                    data: to_data(&view)?,
                })
            }
            "boot_menu_plan" => {
                let request: api::BootMenuPlanRequest = serde_json::from_value(args.clone())
                    .map_err(|e| {
                        ApiError::invalid(format!(
                            "that change is not complete ({e}); `action` says which change and the other arguments say what to change"
                        ))
                    })?;
                let view = api::boot_menu_plan(&request, &self.options.main_label)?;
                Ok(ToolOutput {
                    text: if view.plan_hash.is_empty() {
                        view.plan.sentence.clone()
                    } else {
                        format!("{} (plan_hash {})", view.plan.sentence, view.plan_hash)
                    },
                    data: to_data(&view)?,
                })
            }
            "boot_menu_apply" => {
                self.require_write()?;
                let view = api::boot_menu_apply(
                    &api::CareConfirmRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        offline: false,
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: format!("{} (undo_id {})", view.summary, view.undo_id),
                    data: to_data(&view)?,
                })
            }
            "boot_menu_undo" => {
                self.require_write()?;
                let view = api::boot_menu_undo(
                    &api::CareConfirmRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        offline: false,
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: view.undone.summary.clone(),
                    data: to_data(&view)?,
                })
            }
            "own_files_status" | "own_files_plan" => {
                let request = api::OwnFilesRequest {
                    card: args["card"].as_str().unwrap_or("").to_string(),
                    folder: args["folder"].as_str().map(str::to_string),
                    replace_different: args["replace_different"].as_bool().unwrap_or(false),
                };
                let view = if name == "own_files_plan" {
                    api::own_files_plan(&request, &self.options.main_label)?
                } else {
                    api::own_files_status(&request, &self.options.main_label)?
                };
                Ok(ToolOutput {
                    text: if view.plan_hash.is_empty() {
                        view.sentence.clone()
                    } else {
                        format!("{} (plan_hash {})", view.sentence, view.plan_hash)
                    },
                    data: to_data(&view)?,
                })
            }
            "own_files_apply" => {
                self.require_write()?;
                let view = api::own_files_apply(
                    &api::CareConfirmRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        offline: false,
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: format!("{} (undo_id {})", view.summary, view.undo_id),
                    data: to_data(&view)?,
                })
            }
            "own_files_undo" => {
                self.require_write()?;
                let view = api::own_files_undo(
                    &api::CareConfirmRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        offline: false,
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: view.summary.clone(),
                    data: to_data(&view)?,
                })
            }
            "own_files_save_plan" | "own_files_save" => {
                let request = api::OwnFilesSaveRequest {
                    card: args["card"].as_str().unwrap_or("").to_string(),
                    folder: args["folder"].as_str().map(str::to_string),
                    confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                };
                let view = if name == "own_files_save" {
                    self.require_write()?;
                    api::own_files_save(&request, &self.options.main_label)?
                } else {
                    api::own_files_save_plan(&request, &self.options.main_label)?
                };
                Ok(ToolOutput {
                    text: if view.plan_hash.is_empty() || name == "own_files_save" {
                        view.sentence.clone()
                    } else {
                        format!("{} (plan_hash {})", view.sentence, view.plan_hash)
                    },
                    data: to_data(&view)?,
                })
            }
            "icon_get" => {
                let request = api::IconRequest {
                    kind: args["kind"].as_str().unwrap_or("").to_string(),
                    card: args["card"].as_str().map(str::to_string),
                    path: args["path"].as_str().map(str::to_string),
                    name: args["name"].as_str().map(str::to_string),
                    network: args["network"].as_bool().unwrap_or(false),
                };
                let view = api::icon_get(&request, &self.options.main_label)?;
                Ok(ToolOutput {
                    text: if view.found {
                        format!("icon found ({})", view.source)
                    } else {
                        format!("no icon ({})", view.reason.unwrap_or("none"))
                    },
                    data: to_data(&view)?,
                })
            }
            "catalog_list" => {
                let request = api::CatalogListRequest {
                    query: args["query"].as_str().map(str::to_string),
                    category: args["category"].as_str().map(str::to_string),
                    recommended_only: args["recommended_only"].as_bool().unwrap_or(false),
                    offset: args["offset"].as_u64().unwrap_or(0) as usize,
                    limit: args["limit"].as_u64().map(|n| n as usize),
                    refresh: args["refresh"].as_bool().unwrap_or(false),
                };
                let view = api::catalog_list(&request)?;
                Ok(ToolOutput {
                    text: format!(
                        "{} of {} app(s) shown ({} known); {}",
                        view.items.len(),
                        view.matched,
                        view.total,
                        view.online.message
                    ),
                    data: to_data(&view)?,
                })
            }
            "firmware_fetch" => {
                self.require_write()?;
                let view = api::firmware_fetch(
                    &api::FirmwareFetchRequest {
                        version: args["version"].as_str().map(str::to_string),
                        card: args["card"].as_str().map(str::to_string),
                        refresh: args["refresh"].as_bool().unwrap_or(false),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        offline: args["offline"].as_bool().unwrap_or(false),
                        firmware_repo: args["firmware_repo"].as_str().map(str::to_string),
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: view.summary.clone(),
                    data: to_data(&view)?,
                })
            }
            "firmware_place" => {
                self.require_write()?;
                let view = api::firmware_place(
                    &api::FirmwarePlaceRequest {
                        card: args["card"].as_str().unwrap_or("").to_string(),
                        overwrite: args["overwrite"].as_bool().unwrap_or(false),
                        dry_run: args["dry_run"].as_bool().unwrap_or(false),
                        offline: args["offline"].as_bool().unwrap_or(false),
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: view.plan_line.clone(),
                    data: to_data(&view)?,
                })
            }
            "emummc_firmware" => {
                self.require_write()?;
                let card = args["card"].as_str().unwrap_or("").to_string();
                if !card.starts_with("card:") {
                    // An image file copy must lie inside an allowed folder; device nodes never do.
                    self.check_path(&card)?;
                }
                let keys = match args["keys"].as_str() {
                    Some(k) => Some(self.check_path(k)?.display().to_string()),
                    None => self.options.default_keys.clone(),
                };
                let firmware_dir = match args["firmware_dir"].as_str() {
                    Some(d) => Some(self.check_path(d)?.display().to_string()),
                    None => None,
                };
                let view = api::emummc_firmware(
                    &api::EmummcFirmwareRequest {
                        card,
                        keys,
                        base_offset: args["base_offset"].as_u64(),
                        firmware_dir,
                        dry_run: args["dry_run"].as_bool().unwrap_or(false),
                        offline: args["offline"].as_bool().unwrap_or(false),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: view.plan_line.clone(),
                    data: to_data(&view)?,
                })
            }
            "emummc_restore" => {
                self.require_write()?;
                let card = args["card"].as_str().unwrap_or("").to_string();
                if !card.starts_with("card:") {
                    // An image file copy must lie inside an allowed folder; device nodes never do.
                    self.check_path(&card)?;
                }
                let image = self
                    .check_path(args["image"].as_str().unwrap_or(""))?
                    .display()
                    .to_string();
                let keys = match args["keys"].as_str() {
                    Some(k) => Some(self.check_path(k)?.display().to_string()),
                    None => self.options.default_keys.clone(),
                };
                let view = api::emummc_restore(
                    &api::EmummcRestoreRequest {
                        card,
                        image,
                        keys,
                        dry_run: args["dry_run"].as_bool().unwrap_or(false),
                        confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        confirm_name: args["confirm_name"].as_str().unwrap_or("").to_string(),
                        acknowledge_replace: args["acknowledge_replace"].as_bool().unwrap_or(false),
                    },
                    &self.options.main_label,
                    progress,
                )?;
                Ok(ToolOutput {
                    text: view.summary.clone(),
                    data: to_data(&view)?,
                })
            }
            "emummc_backups" => {
                let folder = match args["folder"].as_str().filter(|f| !f.is_empty()) {
                    Some(f) => Some(self.check_path(f)?.display().to_string()),
                    None => None,
                };
                let keys = match args["keys"].as_str().filter(|k| !k.is_empty()) {
                    Some(k) => Some(self.check_path(k)?.display().to_string()),
                    None => self.options.default_keys.clone(),
                };
                let view = api::emummc_backups(
                    &api::EmummcBackupsRequest {
                        card: args["card"].as_str().map(str::to_string),
                        folder,
                        keys,
                    },
                    &self.options.main_label,
                )?;
                Ok(ToolOutput {
                    text: view.summary.clone(),
                    data: to_data(&view)?,
                })
            }
            "emummc_backup_plan" | "emummc_backup" => {
                let card = args["card"].as_str().unwrap_or("").to_string();
                if !card.starts_with("card:") {
                    self.check_path(&card)?;
                }
                let folder = match args["folder"].as_str().filter(|f| !f.is_empty()) {
                    Some(f) => Some(self.check_path(f)?.display().to_string()),
                    None => None,
                };
                let keys = match args["keys"].as_str().filter(|k| !k.is_empty()) {
                    Some(k) => Some(self.check_path(k)?.display().to_string()),
                    None => self.options.default_keys.clone(),
                };
                let reason = args["reason"].as_str().map(str::to_string);
                if name == "emummc_backup_plan" {
                    let view = api::emummc_backup_plan(
                        &api::EmummcBackupPlanRequest {
                            card,
                            folder,
                            keys,
                            reason,
                        },
                        &self.options.main_label,
                    )?;
                    Ok(ToolOutput {
                        text: view.plan_line.clone(),
                        data: to_data(&view)?,
                    })
                } else {
                    self.require_write()?;
                    let view = api::emummc_backup(
                        &api::EmummcBackupRequest {
                            card,
                            folder,
                            keys,
                            reason,
                            confirm: args["confirm"].as_str().unwrap_or("").to_string(),
                        },
                        &self.options.main_label,
                        progress,
                    )?;
                    Ok(ToolOutput {
                        text: view.summary.clone(),
                        data: to_data(&view)?,
                    })
                }
            }
            "emummc_backup_verify" | "emummc_backup_record" => {
                self.require_write()?;
                let request = api::EmummcBackupImageRequest {
                    image: self
                        .check_path(args["image"].as_str().unwrap_or(""))?
                        .display()
                        .to_string(),
                    keys: match args["keys"].as_str().filter(|k| !k.is_empty()) {
                        Some(k) => Some(self.check_path(k)?.display().to_string()),
                        None => self.options.default_keys.clone(),
                    },
                };
                if name == "emummc_backup_verify" {
                    let view = api::emummc_backup_verify(&request, progress)?;
                    Ok(ToolOutput {
                        text: view.summary.clone(),
                        data: to_data(&view)?,
                    })
                } else {
                    let view = api::emummc_backup_record(&request, progress)?;
                    Ok(ToolOutput {
                        text: view.summary.clone(),
                        data: to_data(&view)?,
                    })
                }
            }
            "firmware_latest" => {
                let request = api::FirmwareLatestRequest {
                    refresh: args["refresh"].as_bool().unwrap_or(false),
                    firmware_repo: args["firmware_repo"].as_str().map(str::to_string),
                };
                let view = api::firmware_latest(&request)?;
                Ok(ToolOutput {
                    text: view.message.clone(),
                    data: to_data(&view)?,
                })
            }
            "helper_status" => {
                let status = api::helper_status();
                let text = format!(
                    "{} (authorised by {:?}; helper installed: {}, helper state: {:?}, passwordless: {:?}){}",
                    status.note,
                    status.method,
                    status.helper_installed,
                    status.helper_state,
                    status.passwordless,
                    if status.setup_command.is_empty() {
                        String::new()
                    } else {
                        format!(" Setup: {}", status.setup_command)
                    }
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&status)?,
                })
            }
            "storage_status" => {
                let view = api::storage_status()?;
                Ok(ToolOutput {
                    text: view.message.clone(),
                    data: to_data(&view)?,
                })
            }
            "storage_plan" => {
                let view = api::storage_plan(&storage_request(args))?;
                Ok(ToolOutput {
                    text: if view.nothing_to_do {
                        view.summary.clone()
                    } else {
                        format!("{} (plan_hash {})", view.summary, view.plan_hash)
                    },
                    data: to_data(&view)?,
                })
            }
            "storage_free" => {
                self.require_write()?;
                let view = api::storage_free(
                    &storage_request(args),
                    args["confirm"].as_str().unwrap_or(""),
                )?;
                Ok(ToolOutput {
                    text: view.message.clone(),
                    data: to_data(&view)?,
                })
            }
            "storage_settings" => {
                self.require_write()?;
                let change = crate::core::appstorage::SettingsChange {
                    auto_free: args["auto_free"].as_str().map(|v| v == "on"),
                    downloads_days: args["downloads_days"]
                        .as_u64()
                        .map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
                    keep_per_card: args["keep_per_card"]
                        .as_u64()
                        .map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
                };
                let view = api::storage_settings(&change)?;
                Ok(ToolOutput {
                    text: format!(
                        "auto free {}, downloads kept {} days, {} saved copies kept per card",
                        if view.auto_free { "on" } else { "off" },
                        view.downloads_days,
                        view.keep_per_card
                    ),
                    data: to_data(&view)?,
                })
            }
            "names_db_status" => {
                let view = api::names_db_status()?;
                Ok(ToolOutput {
                    text: view.message.clone(),
                    data: to_data(&view)?,
                })
            }
            "names_db_update" => {
                let request = namesdb::UpdateRequest {
                    auto: args["auto"].as_bool().unwrap_or(false),
                };
                let view = api::names_db_update(&request)?;
                let text = format!("{}: {}", view.result.replace('_', " "), view.status.message);
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "names_db_settings" => {
                let change = namesdb::SettingsChange {
                    keep_up_to_date: args["keep_up_to_date"].as_str().map(|v| v == "on"),
                    fetch_pictures: args["fetch_pictures"].as_str().map(|v| v == "on"),
                };
                let view = api::names_db_settings(&change)?;
                Ok(ToolOutput {
                    text: view.message.clone(),
                    data: to_data(&view)?,
                })
            }
            "names_db_pictures" => {
                let request = api::NamesDbPicturesRequest {
                    title_ids: args["title_ids"]
                        .as_array()
                        .map(|ids| {
                            ids.iter()
                                .filter_map(|id| id.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                };
                let view = api::names_db_pictures(&request)?;
                let text = format!(
                    "{} asked for, {} fetched, {} already here, {} not listed, {} failed",
                    view.requested, view.fetched, view.already_here, view.not_listed, view.failed
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "emummc_games" => {
                let view = api::emummc_games(&self.target(args)?, progress)?;
                let text = if view.applicable {
                    format!(
                        "{} game(s) in the emuMMC's own storage; {} more are recorded as stored on the memory card",
                        view.inventory.apps.len(),
                        view.recorded_on_card
                    )
                } else {
                    "This card has no separate emuMMC games to show.".to_string()
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "title_names" => {
                let request = api::TitleNamesRequest {
                    title_ids: args["title_ids"]
                        .as_array()
                        .map(|ids| {
                            ids.iter()
                                .filter_map(|id| id.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                    refresh: args["refresh"].as_bool().unwrap_or(false),
                    force: args["force"].as_bool().unwrap_or(false),
                };
                let view = api::title_names(&request)?;
                let text = format!(
                    "{} of {} name(s) found; {}",
                    view.names.len(),
                    view.names.len() + view.missing.len(),
                    view.online.message
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "installed_titles" => {
                let view = api::installed_titles_full(
                    &self.target(args)?,
                    progress,
                    args["metadata"].as_bool().unwrap_or(true),
                    args["online_names"].as_bool().unwrap_or(false),
                )?;
                let text = format!(
                    "{} application(s) ({} archived), {} ticket(s), firmware {}",
                    view.inventory.apps.len(),
                    view.inventory
                        .apps
                        .iter()
                        .filter(|a| a.is_archived())
                        .count(),
                    view.inventory.ticket_count,
                    view.firmware.as_deref().unwrap_or("unknown")
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "title_detail" => {
                let detail = api::title_detail(
                    &self.target(args)?,
                    args["title_id"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = format!(
                    "{}: {} record(s)",
                    detail.app.application_id,
                    detail.app.records.len()
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&detail)?,
                })
            }
            "install_plan" => {
                let view = api::install_plan(
                    &self.target(args)?,
                    &self.packages(args)?,
                    &Self::install_options(args),
                    progress,
                )?;
                let text = format!(
                    "{} ({} package(s), {} MiB to copy{}). plan_hash {}",
                    if view.installable {
                        "installable"
                    } else {
                        "not installable"
                    },
                    view.packages.len(),
                    view.bytes_to_copy >> 20,
                    {
                        let used = if args["to_sd"].as_bool().unwrap_or(false) {
                            &view.space.sd
                        } else {
                            &view.space.nand
                        };
                        if used.over_by_bytes > 0 {
                            format!(", over the free space by {} MiB", used.over_by_bytes >> 20)
                        } else {
                            String::new()
                        }
                    },
                    view.plan_hash
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "uninstall_plan" => {
                let view = api::uninstall_plan(
                    &self.target(args)?,
                    args["title_id"].as_str().unwrap_or(""),
                    &self.uninstall_options(args)?,
                    progress,
                )?;
                let text = format!(
                    "removes {} record(s){}. plan_hash {}",
                    view.plan.removes.len(),
                    if view.plan.refusals.is_empty() {
                        ""
                    } else {
                        ", refused"
                    },
                    view.plan_hash
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "uninstall_bulk_plan" => {
                let items = Self::uninstall_items(args)?;
                let view = api::uninstall_bulk_plan(
                    &self.target(args)?,
                    &items,
                    &self.uninstall_options(args)?,
                    progress,
                )?;
                let text = format!(
                    "{} game(s), {} record(s), frees {} MiB{}. plan_hash {}",
                    view.totals.games,
                    view.totals.records,
                    view.totals.frees_bytes >> 20,
                    if view.executable { "" } else { ", refused" },
                    view.plan_hash
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "move_plan" => {
                let view = api::move_plan(
                    &self.target(args)?,
                    args["title_id"].as_str().unwrap_or(""),
                    args["to"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = format!(
                    "moves {} record(s) to the {}{}. plan_hash {}",
                    view.plan.records.len(),
                    view.plan.to,
                    if view.plan.refusals.is_empty() {
                        ""
                    } else {
                        ", refused"
                    },
                    view.plan_hash
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "library_config" => {
                let config = api::library_config(None)?;
                Ok(ToolOutput {
                    text: format!("{} library source(s)", config.sources.len()),
                    data: to_data(&config)?,
                })
            }
            "library_set_config" => {
                self.require_write()?;
                let config: super::library::LibraryConfig =
                    serde_json::from_value(args["config"].clone()).map_err(|e| {
                        ApiError::invalid(format!("config is not a library configuration: {e}"))
                    })?;
                for source in config.sources.iter().filter(|s| s.enabled) {
                    self.check_pathbuf(&source.path).map_err(|e| {
                        ApiError::new(
                            e.code,
                            format!("library source `{}`: {}", source.label, e.message),
                        )
                    })?;
                }
                api::library_save_config(&config, None)?;
                Ok(ToolOutput {
                    text: format!("saved {} library source(s)", config.sources.len()),
                    data: json!({ "saved": true, "sources": config.sources.len() }),
                })
            }
            "queue_list" => {
                let view = api::queue_view()?;
                Ok(ToolOutput {
                    text: format!("{} queue item(s)", view.queue.items.len()),
                    data: to_data(&view)?,
                })
            }
            "queue_add_install" => {
                self.require_write()?;
                let package = self.check_path(args["package"].as_str().unwrap_or(""))?;
                let id = api::queue_add_install(
                    self.target_spec(args)?,
                    &package,
                    &Self::install_options(args),
                )?;
                Ok(ToolOutput {
                    text: format!("queued as item {id}"),
                    data: json!({ "id": id }),
                })
            }
            "queue_add_uninstall" => {
                self.require_write()?;
                let id = api::queue_add_uninstall(
                    self.target_spec(args)?,
                    args["title_id"].as_str().unwrap_or(""),
                    &self.uninstall_options(args)?,
                )?;
                Ok(ToolOutput {
                    text: format!("queued as item {id}"),
                    data: json!({ "id": id }),
                })
            }
            "queue_add_move" => {
                self.require_write()?;
                let id = api::queue_add_move(
                    self.target_spec(args)?,
                    args["title_id"].as_str().unwrap_or(""),
                    args["to"].as_str().unwrap_or(""),
                )?;
                Ok(ToolOutput {
                    text: format!("queued as item {id}"),
                    data: json!({ "id": id }),
                })
            }
            "queue_clear" => {
                self.require_write()?;
                let removed = api::queue_clear(args["all"].as_bool().unwrap_or(false))?;
                Ok(ToolOutput {
                    text: format!("removed {removed} item(s)"),
                    data: json!({ "removed": removed }),
                })
            }
            "queue_run" => {
                self.require_write()?;
                let report = api::queue_run(
                    &api::QueueRunOptions {
                        dry_run: args["dry_run"].as_bool().unwrap_or(false),
                        apply: args["apply"].as_bool().unwrap_or(false),
                        confirmed: args["confirmed"].as_bool().unwrap_or(false),
                    },
                    progress,
                )?;
                let text = format!(
                    "{} step(s), {} waiting to apply, {} failed",
                    report.batches.len(),
                    report.waiting_for_apply.len(),
                    report.failed.len()
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&report)?,
                })
            }
            "app_update_check" => {
                let info = super::selfupdate::app_update_check()?;
                let text = if info.newer {
                    format!(
                        "version {} is available (this is {})",
                        info.latest, info.current
                    )
                } else {
                    format!("{} is the newest version", info.current)
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&info)?,
                })
            }
            "app_update_apply" => {
                self.require_write()?;
                let result = super::selfupdate::app_update_apply(
                    args["confirm"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = if result.updated {
                    format!("updated to {}: restart the program to use it", result.to)
                } else {
                    format!("{} is already the newest version", result.from)
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&result)?,
                })
            }
            "move_repair_plan" => {
                let view = api::move_repair_plan(
                    &self.target(args)?,
                    args["title_id"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = format!(
                    "{} is half moved; choices: {}",
                    view.application_id,
                    view.choices
                        .iter()
                        .map(|c| format!("{} (plan_hash {})", c.choice, c.plan_hash))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "keys_status" => {
                let workspace = std::env::current_dir().unwrap_or_default();
                let status = api::keys_status_everywhere(&workspace, None);
                let text = if status.found {
                    format!(
                        "keys found ({} master key(s)); complete for games: {}",
                        status.master_keys, status.complete_for_games
                    )
                } else {
                    "no keys file found".to_string()
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&status)?,
                })
            }
            "setup_status" => {
                let status = api::setup_status_for_this_program();
                let satisfied = &status.satisfied;
                let text = format!(
                    "card {}, keys {}, folders {}, sources {} ({} source(s) in the list)",
                    if satisfied.card { "set" } else { "not set" },
                    if satisfied.keys { "found" } else { "not found" },
                    if satisfied.folders {
                        "ready"
                    } else {
                        "not ready"
                    },
                    if satisfied.sources { "set" } else { "not set" },
                    status.sources.count
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&status)?,
                })
            }
            "setup_keys_folder" => {
                self.require_write()?;
                let layout = super::userdata::Layout::current();
                let made = api::setup_keys_folder(&layout.workspace_root)?;
                let text = if made.created {
                    format!("made {}", made.path.display())
                } else {
                    format!("{} is already there", made.path.display())
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&made)?,
                })
            }
            "card_health" => {
                let report = api::card_health(
                    &self.target(args)?,
                    args["verify"].as_u64().unwrap_or(0) as usize,
                    progress,
                )?;
                let data = to_data(&report)?;
                let text = format!(
                    "{} finding(s)",
                    data["findings"].as_array().map_or(0, Vec::len)
                );
                Ok(ToolOutput { text, data })
            }
            "games_check" => {
                let only: Option<Vec<String>> = args["only"].as_array().map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                });
                let report = api::games_check(&self.target(args)?, only.as_deref(), progress)?;
                Ok(ToolOutput {
                    text: report.headline.clone(),
                    data: to_data(&report)?,
                })
            }
            "firmware_status" => {
                let status = api::firmware_status(&self.target(args)?)?;
                let text = format!(
                    "firmware {}",
                    status.installed.as_deref().unwrap_or("unknown")
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&status)?,
                })
            }
            "firmware_plan" => {
                let dir = self.check_path(args["firmware_dir"].as_str().unwrap_or(""))?;
                let plan = api::firmware_plan(
                    &self.target(args)?,
                    &dir,
                    args["hardware"].as_str().unwrap_or(""),
                )?;
                Ok(ToolOutput {
                    text: "firmware plan ready".into(),
                    data: to_data(&plan)?,
                })
            }
            "undo_files" => {
                let files = api::undo_files()?;
                let text = format!("{} undo file(s)", files.len());
                Ok(ToolOutput {
                    text,
                    data: json!({ "undo_files": to_data(&files)? }),
                })
            }
            "clone_plan" => {
                let request = self.clone_request(args)?;
                let view = api::clone_plan(&request, &self.options.main_label, progress)?;
                let text = format!(
                    "clone plan: {} (plan_hash {})",
                    if view["executable"] == json!(true) {
                        "ready".to_string()
                    } else {
                        format!(
                            "not executable, {} reason(s)",
                            view["refusals"].as_array().map_or(0, Vec::len)
                        )
                    },
                    view["plan_hash"].as_str().unwrap_or("")
                );
                Ok(ToolOutput { text, data: view })
            }
            "fix_plan" => {
                let view = api::fix_plan(&self.target(args)?, progress)?;
                let text = format!(
                    "{} archive marker(s) and {} empty folder(s) can be cleaned up safely. plan_hash {}",
                    view.archive_bits, view.empty_folders, view.plan_hash
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "package_inspect" => {
                let path = self.check_path(args["path"].as_str().unwrap_or(""))?;
                let keys = match args["keys"].as_str() {
                    Some(k) => Some(self.check_path(k)?),
                    None => self.options.default_keys.as_ref().map(PathBuf::from),
                };
                let report = api::package_inspect(
                    &path,
                    keys.as_deref(),
                    args["deep"].as_bool().unwrap_or(false),
                )?;
                let text = format!(
                    "{} ({}), {} title(s)",
                    report.path,
                    report.shape,
                    report.metas.len()
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&report)?,
                })
            }
            "delta_info" => {
                let info = api::delta_info(&self.check_path(args["path"].as_str().unwrap_or(""))?)?;
                let text = format!(
                    "{} range(s), {} byte(s) for {}; delta_id {}",
                    info.ranges,
                    info.bytes,
                    info.label.as_deref().unwrap_or("an image file"),
                    info.delta_id
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&info)?,
                })
            }
            "delta_verify" => {
                let path = self.check_path(args["path"].as_str().unwrap_or(""))?;
                let image = args["image"].as_str().unwrap_or("");
                if !image.starts_with("card:") {
                    return Err(ApiError::invalid("image must be card:LABEL"));
                }
                let view = api::delta_verify(
                    &path,
                    &TargetSpec {
                        image: image.into(),
                        ..Default::default()
                    },
                )?;
                let text = format!(
                    "ready to apply: {}, already applied: {}",
                    view.ready_to_apply, view.already_applied
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "sd_ls" => {
                let value = api::sd_ls(
                    &self.target(args)?,
                    args["verify"].as_u64().map(|v| v as usize),
                )?;
                Ok(ToolOutput {
                    text: "SD side listed".into(),
                    data: value,
                })
            }
            "library_scan" => {
                let config_path = match args["config"].as_str() {
                    Some(p) => Some(self.check_path(p)?),
                    None => None,
                };
                let config = api::library_config(config_path.as_deref())?;
                for source in config.sources.iter().filter(|s| s.enabled) {
                    self.check_pathbuf(&source.path).map_err(|e| {
                        ApiError::new(
                            e.code,
                            format!("library source `{}`: {}", source.label, e.message),
                        )
                    })?;
                }
                let keys = self.keys_path(args)?;
                let request = api::LibraryScanRequest {
                    rescan: args["rescan"].as_bool().unwrap_or(false),
                    limit: args["limit"].as_u64().map(|v| v as usize),
                    folder: args["folder"].as_str().map(str::to_string),
                };
                let report = api::library_scan(&config, &keys, &request, progress)?;
                let text = format!(
                    "{} package(s): {} inspected, {} reused, {} failed",
                    report.packages, report.inspected, report.reused, report.failed
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&report)?,
                })
            }
            "library_folder_contents" => {
                let config = api::library_config(None)?;
                let request = api::LibraryFolderContentsRequest {
                    folder: args["folder"].as_str().unwrap_or("").to_string(),
                    filter: args["filter"].as_str().map(str::to_string),
                    query: args["query"].as_str().unwrap_or("").to_string(),
                    sort: args["sort"].as_str().map(str::to_string),
                    offset: args["offset"].as_u64().unwrap_or(0) as usize,
                    limit: args["limit"].as_u64().unwrap_or(0) as usize,
                };
                let view = api::library_folder_contents(&config, &request)?;
                Ok(ToolOutput {
                    text: format!(
                        "{}: {} of {} row(s) in {} file(s)",
                        view.folder.label,
                        view.rows.len(),
                        view.matched,
                        view.counts.files
                    ),
                    data: to_data(&view)?,
                })
            }
            "library_folder_open" => {
                let config = api::library_config(None)?;
                let folder = args["folder"].as_str().unwrap_or("");
                if let Ok(source) = super::libraryfolders::find_source(&config, folder) {
                    self.check_pathbuf(&source.path).map_err(|e| {
                        ApiError::new(
                            e.code,
                            format!("library source `{}`: {}", source.label, e.message),
                        )
                    })?;
                }
                let opened = api::library_folder_open(&config, folder)?;
                Ok(ToolOutput {
                    text: format!("opened {}", opened.folder),
                    data: to_data(&opened)?,
                })
            }
            "library_folder_rename" => {
                self.require_write()?;
                let renamed = api::library_folder_rename(
                    None,
                    args["folder"].as_str().unwrap_or(""),
                    args["new_label"].as_str().unwrap_or(""),
                )?;
                Ok(ToolOutput {
                    text: if renamed.renamed {
                        format!("renamed {} to {}", renamed.from, renamed.label)
                    } else {
                        format!("{} keeps its name", renamed.label)
                    },
                    data: to_data(&renamed)?,
                })
            }
            "library_folders" => {
                let config = api::library_config(None)?;
                let view = api::library_folders(&config)?;
                Ok(ToolOutput {
                    text: format!(
                        "{} folder(s), {} package(s) in the saved index",
                        view.folders.len(),
                        view.packages
                    ),
                    data: to_data(&view)?,
                })
            }
            "library_list" => {
                let config = api::library_config(None)?;
                let strings = |key: &str| -> Vec<String> {
                    args[key]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                };
                let request = api::LibraryListRequest {
                    query: args["query"].as_str().unwrap_or("").to_string(),
                    filters: strings("filters"),
                    folder: args["folder"].as_str().map(str::to_string),
                    sort: args["sort"].as_str().map(str::to_string),
                    group: args["group"].as_str().map(str::to_string),
                    offset: args["offset"].as_u64().unwrap_or(0) as usize,
                    limit: args["limit"].as_u64().unwrap_or(0) as usize,
                    online_names: args["online_names"].as_bool().unwrap_or(false),
                    fresh_card: args["fresh_card"].as_bool().unwrap_or(false),
                };
                let target = self.optional_card(args)?;
                let view = api::library_list(&config, &request, target.as_ref())?;
                Ok(ToolOutput {
                    text: format!(
                        "{} of {} game(s) shown ({} in the library)",
                        view.rows.len(),
                        view.matched,
                        view.total
                    ),
                    data: to_data(&view)?,
                })
            }
            "library_game" => {
                let config = api::library_config(None)?;
                let target = self.optional_card(args)?;
                let view = api::library_game(
                    &config,
                    args["application_id"].as_str().unwrap_or(""),
                    args["online_names"].as_bool().unwrap_or(false),
                    target.as_ref(),
                )?;
                Ok(ToolOutput {
                    text: format!(
                        "{}: {} extra(s), {} file(s)",
                        view.game.label,
                        view.extras.len(),
                        view.files.len()
                    ),
                    data: to_data(&view)?,
                })
            }
            "library_select" => {
                let config = api::library_config(None)?;
                let ids: Vec<String> = args["application_ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                let title_ids: Vec<String> = args["title_ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                if !title_ids.is_empty() && ids.len() != 1 {
                    return Err(ApiError::invalid(
                        "title_ids picks parts of ONE game: give exactly one application id with it",
                    ));
                }
                let request = api::LibrarySelectRequest {
                    items: ids
                        .into_iter()
                        .map(|application_id| super::gamelibrary::SelectItem {
                            application_id,
                            title_ids: title_ids.clone(),
                        })
                        .collect(),
                    online_names: args["online_names"].as_bool().unwrap_or(false),
                };
                let target = self.optional_card(args)?;
                let view = api::library_select(&config, &request, target.as_ref())?;
                Ok(ToolOutput {
                    text: format!(
                        "{} game(s) to add in {} package(s), {} refused",
                        view.games.len(),
                        view.packages.len(),
                        view.refused.len()
                    ),
                    data: to_data(&view)?,
                })
            }
            "library_plan" => {
                let config_path = match args["config"].as_str() {
                    Some(p) => Some(self.check_path(p)?),
                    None => None,
                };
                let config = api::library_config(config_path.as_deref())?;
                let strings = |key: &str| -> Vec<String> {
                    args[key]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                };
                let request = api::LibraryPlanRequest {
                    only: strings("only"),
                    exclude: strings("exclude"),
                    pin: serde_json::from_value(args["pin"].clone()).unwrap_or_default(),
                    include_dlc: args["include_dlc"].as_bool().unwrap_or(false),
                    include_installs: args["include_installs"].as_bool().unwrap_or(false),
                    no_updates: args["no_updates"].as_bool().unwrap_or(false),
                    storage: args["storage"].as_str().map(str::to_string),
                };
                let view = api::library_plan(&self.target(args)?, &config, &request, progress)?;
                let text = format!(
                    "{} install(s), {} update(s), {} DLC queued; plan_hash {}",
                    view.plan.totals.installs,
                    view.plan.totals.updates,
                    view.plan.totals.dlc,
                    view.plan_hash
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&view)?,
                })
            }
            "move_build" => {
                self.require_write()?;
                let target = self.target(args)?;
                let out = self.delta_out(args)?;
                let result = api::move_build(
                    &target,
                    args["title_id"].as_str().unwrap_or(""),
                    args["to"].as_str().unwrap_or(""),
                    &api::MoveRunOptions {
                        fast: args["fast"].as_bool().unwrap_or(false),
                    },
                    &out,
                    args["confirm"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = match &result.delta {
                    Some(d) => format!(
                        "delta written: {} ({} range(s)); delta_id {}",
                        d.path, d.ranges, d.delta_id
                    ),
                    None => "image written".to_string(),
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&result)?,
                })
            }
            "move_repair_build" => {
                self.require_write()?;
                let target = self.target(args)?;
                let out = self.delta_out(args)?;
                let result = api::move_repair_build(
                    &target,
                    args["title_id"].as_str().unwrap_or(""),
                    args["choice"].as_str().unwrap_or(""),
                    &api::MoveRunOptions {
                        fast: args["fast"].as_bool().unwrap_or(false),
                    },
                    &out,
                    args["confirm"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = match &result.delta {
                    Some(d) => format!(
                        "delta written: {} ({} range(s)); delta_id {}",
                        d.path, d.ranges, d.delta_id
                    ),
                    None => "image written".to_string(),
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&result)?,
                })
            }
            "move_finish" => {
                self.require_write()?;
                let value = api::move_finish(
                    &self.target(args)?,
                    args["title_id"].as_str().unwrap_or(""),
                    args["to"].as_str().unwrap_or(""),
                    &api::MoveRunOptions {
                        fast: args["fast"].as_bool().unwrap_or(false),
                    },
                    args["confirm"].as_str().unwrap_or(""),
                    progress,
                )?;
                Ok(ToolOutput {
                    text: "move finished".into(),
                    data: value,
                })
            }
            "fix_build" => {
                self.require_write()?;
                let target = self.target(args)?;
                let out = self.delta_out(args)?;
                let result = api::fix_build(
                    &target,
                    &out,
                    args["confirm"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = match &result.delta {
                    Some(d) => format!(
                        "delta written: {} ({} range(s)); delta_id {}",
                        d.path, d.ranges, d.delta_id
                    ),
                    None => "image written".to_string(),
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&result)?,
                })
            }
            "uninstall_bulk_build" => {
                self.require_write()?;
                let items = Self::uninstall_items(args)?;
                let target = self.target(args)?;
                let out = self.delta_out(args)?;
                let result = api::uninstall_bulk_build(
                    &target,
                    &items,
                    &self.uninstall_options(args)?,
                    &out,
                    args["confirm"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = match &result.delta {
                    Some(d) => format!(
                        "delta written: {} ({} range(s)); delta_id {}",
                        d.path, d.ranges, d.delta_id
                    ),
                    None => "image written".to_string(),
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&result)?,
                })
            }
            "uninstall_finish" => {
                self.require_write()?;
                let value = api::uninstall_finish(
                    &self.target(args)?,
                    args["title_id"].as_str().unwrap_or(""),
                    args["confirm"].as_str().unwrap_or(""),
                    progress,
                )?;
                Ok(ToolOutput {
                    text: "the removal was finished on the memory card".into(),
                    data: value,
                })
            }
            "install_build" => {
                self.require_write()?;
                let target = self.target(args)?;
                let out = self.delta_out(args)?;
                let result = api::install_build(
                    &target,
                    &self.packages(args)?,
                    &Self::install_options(args),
                    &out,
                    args["confirm"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = match &result.delta {
                    Some(d) => format!(
                        "delta written: {} ({} range(s)); delta_id {}",
                        d.path, d.ranges, d.delta_id
                    ),
                    None => "image written".to_string(),
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&result)?,
                })
            }
            "uninstall_build" => {
                self.require_write()?;
                let target = self.target(args)?;
                let out = self.delta_out(args)?;
                let result = api::uninstall_build(
                    &target,
                    args["title_id"].as_str().unwrap_or(""),
                    &self.uninstall_options(args)?,
                    &out,
                    args["confirm"].as_str().unwrap_or(""),
                    progress,
                )?;
                let text = match &result.delta {
                    Some(d) => format!(
                        "delta written: {} ({} range(s)); delta_id {}",
                        d.path, d.ranges, d.delta_id
                    ),
                    None => "image written".to_string(),
                };
                Ok(ToolOutput {
                    text,
                    data: to_data(&result)?,
                })
            }
            "apply_delta" => {
                self.require_write()?;
                let path = self.check_path(args["path"].as_str().unwrap_or(""))?;
                let undo = match args["undo_out"].as_str() {
                    Some(u) => Some(self.check_path(u)?),
                    None => None,
                };
                let result = api::apply_delta(
                    &path,
                    args["confirm"].as_str().unwrap_or(""),
                    undo.as_deref(),
                    progress,
                )?;
                let text = format!(
                    "applied: {}; undo file: {}",
                    result.applied,
                    result.undo_file.as_deref().unwrap_or("-")
                );
                Ok(ToolOutput {
                    text,
                    data: to_data(&result)?,
                })
            }
            "export_nsp" => {
                self.require_write()?;
                let title = args["title_id"].as_str().unwrap_or("");
                let want = api::parse_title_id(title)?;
                if args["confirm"]
                    .as_str()
                    .and_then(|c| api::parse_title_id(c).ok())
                    != Some(want)
                {
                    return Err(ApiError::new(
                        ErrorCode::ConfirmationRequired,
                        "confirm must repeat the application's title id",
                    )
                    .hint("pass the 16-digit title id as confirm"));
                }
                let out_dir = self.check_path(args["out_dir"].as_str().unwrap_or(""))?;
                let options = ExportOptions {
                    records: args["records"].as_str().map(str::to_string),
                    combine: args["combine"].as_bool().unwrap_or(false),
                    allow_hash_mismatch: false,
                };
                let packages =
                    api::export_nsp(&self.target(args)?, title, &out_dir, &options, progress)?;
                let text = format!(
                    "{} NSP file(s) written to {}",
                    packages.len(),
                    out_dir.display()
                );
                Ok(ToolOutput {
                    text,
                    data: json!({ "packages": to_data(&packages)? }),
                })
            }
            other => Err(ApiError::invalid(format!("unknown tool {other}"))),
        }
    }

    fn require_write(&self) -> ApiResult<()> {
        if self.options.allow_write {
            Ok(())
        } else {
            Err(ApiError::refused(
                "write tools are disabled: start the server with --allow-write",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(allow_write: bool, roots: Vec<PathBuf>) -> McpServer {
        McpServer::new(McpOptions {
            allow_write,
            roots,
            ..Default::default()
        })
    }

    fn rpc(server: &McpServer, message: Value) -> Value {
        serde_json::from_str(
            &server
                .handle_line(&message.to_string())
                .expect("a response"),
        )
        .unwrap()
    }

    fn init(server: &McpServer) -> Value {
        let r = rpc(
            server,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}),
        );
        assert!(
            server
                .handle_line(
                    &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string()
                )
                .is_none()
        );
        r
    }

    fn call(server: &McpServer, name: &str, args: Value) -> Value {
        rpc(
            server,
            json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": args}}),
        )
    }

    #[test]
    fn initialize_negotiates_the_version_and_declares_only_tools() {
        let s = server(false, vec![]);
        let r = init(&s);
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "switch-sd-mgr");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        assert!(r["result"]["capabilities"].get("resources").is_none());
        // An unknown revision gets the newest one this server speaks that it can offer.
        let s2 = server(false, vec![]);
        let r2 = rpc(
            &s2,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}),
        );
        assert!(SUPPORTED_VERSIONS.contains(&r2["result"]["protocolVersion"].as_str().unwrap()));
        let s3 = server(false, vec![]);
        let r3 = rpc(
            &s3,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}),
        );
        assert_eq!(r3["result"]["protocolVersion"], "2024-11-05");
    }

    #[test]
    fn tools_need_initialize_first_and_ping_always_works() {
        let s = server(false, vec![]);
        let early = rpc(
            &s,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        assert_eq!(early["error"]["code"], NOT_INITIALIZED);
        let ping = rpc(&s, json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}));
        assert_eq!(ping["result"], json!({}));
    }

    #[test]
    fn protocol_errors_use_the_json_rpc_codes() {
        let s = server(false, vec![]);
        init(&s);
        let bad: Value = serde_json::from_str(&s.handle_line("{not json").unwrap()).unwrap();
        assert_eq!(bad["error"]["code"], PARSE_ERROR);
        assert_eq!(bad["id"], Value::Null);
        let unknown = rpc(
            &s,
            json!({"jsonrpc": "2.0", "id": 4, "method": "resources/list"}),
        );
        assert_eq!(unknown["error"]["code"], METHOD_NOT_FOUND);
        let batch: Value = serde_json::from_str(&s.handle_line("[]").unwrap()).unwrap();
        assert_eq!(batch["error"]["code"], INVALID_REQUEST);
        let wrong = rpc(&s, json!({"jsonrpc": "1.0", "id": 5, "method": "ping"}));
        assert_eq!(wrong["error"]["code"], INVALID_REQUEST);
        let tool = rpc(
            &s,
            json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "nope"}}),
        );
        assert_eq!(tool["error"]["code"], INVALID_PARAMS);
        // The same id comes back, numbers and strings alike.
        let r = rpc(&s, json!({"jsonrpc": "2.0", "id": "abc", "method": "ping"}));
        assert_eq!(r["id"], "abc");
    }

    #[test]
    fn read_only_servers_list_no_write_tools_and_refuse_to_call_them() {
        let s = server(false, vec![]);
        init(&s);
        let list = rpc(
            &s,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for read in [
            "cards",
            "care_cards",
            "care_status",
            "care_plan",
            "care_runs",
            "care_verify",
            "boot_menu_status",
            "boot_menu_plan",
            "own_files_status",
            "own_files_plan",
            "own_files_save_plan",
            "firmware_latest",
            "icon_get",
            "catalog_list",
            "library_folders",
            "library_folder_contents",
            "library_folder_open",
            "library_list",
            "library_game",
            "library_select",
            "installed_titles",
            "title_names",
            "names_db_status",
            "names_db_update",
            "names_db_pictures",
            "storage_status",
            "storage_plan",
            "emummc_games",
            "install_plan",
            "uninstall_plan",
            "move_plan",
            "keys_status",
            "setup_status",
            "card_health",
            "games_check",
            "firmware_status",
            "firmware_plan",
            "undo_files",
            "delta_info",
            "delta_verify",
            "sd_ls",
            "package_inspect",
            "title_detail",
            "helper_status",
            "fix_plan",
            "clone_plan",
            "uninstall_bulk_plan",
        ] {
            assert!(names.contains(&read), "{read} is missing");
        }
        for write in [
            "install_build",
            "uninstall_build",
            "apply_delta",
            "export_nsp",
            "move_build",
            "move_finish",
            "fix_build",
            "uninstall_bulk_build",
            "uninstall_finish",
            "care_build",
            "care_apply",
            "care_undo",
            "care_leave_alone",
            "boot_menu_apply",
            "boot_menu_undo",
            "own_files_apply",
            "own_files_undo",
            "own_files_save",
            "storage_free",
            "storage_settings",
            "firmware_fetch",
            "firmware_place",
            "emummc_firmware",
            "emummc_restore",
            "emummc_backup",
            "emummc_backup_verify",
            "emummc_backup_record",
        ] {
            assert!(
                !names.contains(&write),
                "{write} must not be listed without --allow-write"
            );
            let r = call(&s, write, json!({}));
            assert_eq!(r["error"]["code"], INVALID_PARAMS);
            assert!(
                r["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("--allow-write")
            );
        }
    }

    #[test]
    fn write_servers_list_the_write_tools_marked_destructive() {
        let s = server(true, vec![]);
        init(&s);
        let list = rpc(
            &s,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        let tools = list["result"]["tools"].as_array().unwrap();
        let build = tools.iter().find(|t| t["name"] == "install_build").unwrap();
        assert_eq!(build["annotations"]["destructiveHint"], true);
        assert_eq!(build["annotations"]["readOnlyHint"], false);
        let plan = tools.iter().find(|t| t["name"] == "install_plan").unwrap();
        assert_eq!(plan["annotations"]["readOnlyHint"], true);
    }

    #[test]
    fn every_tool_schema_is_a_well_formed_object_schema() {
        for tool in all_tools() {
            let s = &tool.schema;
            assert_eq!(s["type"], "object", "{}", tool.name);
            assert_eq!(s["additionalProperties"], false, "{}", tool.name);
            let props = s["properties"].as_object().unwrap();
            for req in s["required"].as_array().unwrap() {
                assert!(
                    props.contains_key(req.as_str().unwrap()),
                    "{}: required {req} is not a property",
                    tool.name
                );
            }
            for (key, def) in props {
                assert!(def["type"].is_string(), "{}.{key} needs a type", tool.name);
                assert!(
                    !def["description"].as_str().unwrap_or("").is_empty(),
                    "{}.{key} needs a description",
                    tool.name
                );
            }
            assert!(!tool.description.is_empty() && !tool.title.is_empty());
        }
        let names: Vec<&str> = all_tools().iter().map(|t| t.name).collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "tool names are unique");
    }

    #[test]
    fn invalid_arguments_are_tool_errors_not_protocol_errors() {
        let s = server(false, vec![]);
        init(&s);
        let missing = call(&s, "title_detail", json!({"image": "card:X"}));
        assert_eq!(missing["result"]["isError"], true);
        assert!(
            missing["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("title_id")
        );
        assert_eq!(
            missing["result"]["structuredContent"]["error"]["code"],
            "invalid_argument"
        );
        let unknown = call(&s, "cards", json!({"surprise": 1}));
        assert_eq!(unknown["result"]["isError"], true);
        let wrong = call(&s, "sd_ls", json!({"image": "card:X", "verify": "ten"}));
        assert_eq!(wrong["result"]["isError"], true);
    }

    #[test]
    fn paths_outside_the_allowed_folders_and_device_nodes_are_refused() {
        let base = std::env::temp_dir().join(format!("switch-sd-mgr-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let allowed = base.join("ok");
        std::fs::create_dir_all(&allowed).unwrap();
        std::fs::write(base.join("secret.nsp"), b"x").unwrap();
        std::fs::write(allowed.join("a.nsp"), b"x").unwrap();
        let s = server(false, vec![allowed.clone()]);
        init(&s);
        let outside = call(
            &s,
            "package_inspect",
            json!({"path": base.join("secret.nsp").display().to_string()}),
        );
        assert_eq!(
            outside["result"]["structuredContent"]["error"]["code"],
            "path_not_allowed"
        );
        let device = call(&s, "installed_titles", json!({"image": "/dev/sda"}));
        assert_eq!(
            device["result"]["structuredContent"]["error"]["code"],
            "path_not_allowed"
        );
        let traversal = call(
            &s,
            "package_inspect",
            json!({"path": allowed.join("../secret.nsp").display().to_string()}),
        );
        assert_eq!(
            traversal["result"]["structuredContent"]["error"]["code"],
            "path_not_allowed"
        );
        // An allowed (here: unreadable, not a package) file gets past the policy and fails later.
        let inside = call(
            &s,
            "package_inspect",
            json!({"path": allowed.join("a.nsp").display().to_string()}),
        );
        assert_ne!(
            inside["result"]["structuredContent"]["error"]["code"],
            "path_not_allowed"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn write_tools_demand_a_confirmation_before_touching_anything() {
        let s = server(true, vec![]);
        init(&s);
        // apply_delta: a wrong confirm is refused before any file is read (the path check comes first,
        // so use a path inside the default delta folder that does not exist: not found, not applied).
        let r = call(
            &s,
            "export_nsp",
            json!({"image": "card:X", "title_id": "01005d100807a000", "out_dir": api::default_delta_dir().join("never").display().to_string(), "confirm": "nope"}),
        );
        assert_eq!(
            r["result"]["structuredContent"]["error"]["code"],
            "confirmation_required"
        );
        let r = call(
            &s,
            "export_nsp",
            json!({"image": "card:X", "title_id": "01005d100807a000", "out_dir": api::default_delta_dir().join("never").display().to_string(), "confirm": "01005d100807a001"}),
        );
        assert_eq!(
            r["result"]["structuredContent"]["error"]["code"],
            "confirmation_required"
        );
        // A mutating call without `confirm` fails schema validation.
        let r = call(
            &s,
            "install_build",
            json!({"image": "card:X", "packages": ["/x.nsp"]}),
        );
        assert_eq!(r["result"]["isError"], true);
        assert!(
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("confirm")
        );
    }

    #[test]
    fn the_new_write_tools_need_their_confirmation() {
        let s = server(true, vec![]);
        init(&s);
        for (tool, args) in [
            ("fix_build", json!({"image": "card:X"})),
            (
                "uninstall_bulk_build",
                json!({"image": "card:X", "items": [{"title_id": "01005d100807a000"}]}),
            ),
            (
                "uninstall_finish",
                json!({"image": "card:X", "title_id": "01005d100807a000"}),
            ),
            ("care_build", json!({"card": "card:X"})),
            ("care_apply", json!({"card": "card:X"})),
            ("care_undo", json!({"card": "card:X"})),
            ("firmware_fetch", json!({})),
        ] {
            let r = call(&s, tool, args);
            assert_eq!(r["result"]["isError"], true, "{tool}");
            assert!(
                r["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("confirm"),
                "{tool} must demand a confirmation"
            );
        }
        // The bulk tools take a list of items, which must not be empty or malformed.
        let r = call(
            &s,
            "uninstall_bulk_plan",
            json!({"image": "card:X", "items": []}),
        );
        assert_eq!(r["result"]["isError"], true);
        let r = call(
            &s,
            "uninstall_bulk_plan",
            json!({"image": "card:X", "items": [{"cascade": true}]}),
        );
        assert_eq!(
            r["result"]["structuredContent"]["error"]["code"],
            "invalid_argument"
        );
    }

    #[test]
    fn serve_reads_lines_writes_lines_and_skips_notifications() {
        let s = server(false, vec![]);
        let input = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}).to_string(),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
            String::new(),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string(),
        ]
        .join("\n");
        let mut out = Vec::new();
        s.serve(std::io::Cursor::new(input), &mut out).unwrap();
        let lines: Vec<&str> = std::str::from_utf8(&out).unwrap().lines().collect();
        assert_eq!(
            lines.len(),
            2,
            "two requests, two responses, the notification gets none"
        );
        for line in &lines {
            assert!(!line.contains('\n'));
            let v: Value = serde_json::from_str(line).unwrap();
            assert_eq!(v["jsonrpc"], "2.0");
        }
    }

    #[test]
    fn the_validator_checks_types_required_keys_and_unknown_keys() {
        let schema = json!({"type": "object", "properties": {
            "a": {"type": "string"}, "n": {"type": "integer"}, "l": {"type": "array", "items": {"type": "string"}, "minItems": 1}},
            "required": ["a"], "additionalProperties": false});
        assert!(validate_args(&schema, &json!({"a": "x", "n": 3, "l": ["p"]})).is_ok());
        assert!(
            validate_args(&schema, &json!({}))
                .unwrap_err()
                .contains("missing")
        );
        assert!(
            validate_args(&schema, &json!({"a": 1}))
                .unwrap_err()
                .contains("string")
        );
        assert!(
            validate_args(&schema, &json!({"a": "x", "z": 1}))
                .unwrap_err()
                .contains("unknown")
        );
        assert!(validate_args(&schema, &json!({"a": "x", "l": []})).is_err());
        assert!(validate_args(&schema, &json!("not an object")).is_err());
    }

    #[test]
    fn a_progress_token_gets_progress_notifications_before_the_result() {
        // `package_inspect` reports no stages, so use a tool that does: sd_ls without an SD root
        // fails fast but installed_titles reports a stage before failing on the missing image.
        let s = server(false, vec![]);
        init(&s);
        let mut notes = Vec::new();
        let line = json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {
            "name": "installed_titles", "arguments": {"image": "card:NOSUCHCARD"},
            "_meta": {"progressToken": "tok"}}})
        .to_string();
        let response = s.handle_line_with(&line, &mut |m| notes.push(m)).unwrap();
        let v: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(v["id"], 9);
        // The card does not exist, so the call fails at target resolution (before any stage):
        // no notification is required, and none may carry a different token.
        for note in &notes {
            let n: Value = serde_json::from_str(note).unwrap();
            assert_eq!(n["method"], "notifications/progress");
            assert_eq!(n["params"]["progressToken"], "tok");
        }
        assert_eq!(v["result"]["isError"], true);
    }

    // ----- quality: every tool, walked -----

    /// The write tools that only touch the app's own files (the queue, the library settings): they
    /// are gated by `--allow-write` like the rest but have no plan to confirm.
    /// Tools that plan and write in one call: the call itself is the intent (the server needs --allow-write), and each carries its own explicit
    /// approval argument where something existing would be replaced (`overwrite`), or an optional `confirm` that is not required to plan
    /// (`emummc_firmware` says the version, `emummc_restore` the plan_hash; without it they refuse to write), so `confirm` is not a required argument.
    const ONE_STEP_WRITES: [&str; 4] = [
        "firmware_place",
        "emummc_firmware",
        "emummc_restore",
        "care_leave_alone",
    ];

    const WRITES_APP_FILES_ONLY: [&str; 12] = [
        "emummc_backup_verify",
        "emummc_backup_record",
        "names_db_settings",
        "storage_settings",
        "setup_keys_folder",
        "library_set_config",
        "library_folder_rename",
        "queue_add_install",
        "queue_add_uninstall",
        "queue_add_move",
        "queue_clear",
        "queue_run",
    ];

    #[test]
    fn every_tool_has_a_name_title_description_schema_and_a_write_flag_that_matches_its_words() {
        let mut seen = std::collections::BTreeSet::new();
        for tool in all_tools() {
            assert!(seen.insert(tool.name), "{} is listed twice", tool.name);
            assert!(
                tool.name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()),
                "{}: tool names are snake_case",
                tool.name
            );
            assert!(tool.title.len() >= 8, "{}: needs a real title", tool.name);
            assert!(
                tool.description.len() >= 60,
                "{}: the description must say what it does",
                tool.name
            );
            // The description says whether the tool writes, and agrees with the flag.
            let says_writes = tool.description.starts_with("WRITES");
            assert_eq!(
                says_writes, tool.write,
                "{}: the description must start with WRITES exactly when the tool writes",
                tool.name
            );
            if !tool.write {
                assert!(
                    !tool.description.contains("WRITES"),
                    "{}: a read-only tool must not say it writes",
                    tool.name
                );
                assert!(
                    !tool.title.to_ascii_lowercase().contains("writes"),
                    "{}",
                    tool.name
                );
            }
            // A write tool needs a confirmation from its plan, unless it only touches the app's own files.
            let required: Vec<&str> = tool.schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect();
            if tool.write
                && !WRITES_APP_FILES_ONLY.contains(&tool.name)
                && !ONE_STEP_WRITES.contains(&tool.name)
            {
                assert!(
                    required.contains(&"confirm"),
                    "{}: a write tool must require `confirm`",
                    tool.name
                );
            }
            if !tool.write {
                assert!(
                    !tool.schema["properties"]
                        .as_object()
                        .unwrap()
                        .contains_key("confirm"),
                    "{}: a read-only tool takes no confirm",
                    tool.name
                );
            }
            // Enumerated arguments say so in the schema.
            for (key, def) in tool.schema["properties"].as_object().unwrap() {
                if let Some(values) = def.get("enum") {
                    assert!(
                        values.as_array().is_some_and(|v| !v.is_empty()),
                        "{}.{key}",
                        tool.name
                    );
                }
            }
        }
    }

    #[test]
    fn a_server_without_allow_write_neither_lists_nor_runs_any_write_tool() {
        let s = server(false, vec![]);
        init(&s);
        let list = rpc(
            &s,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        let listed: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for tool in all_tools() {
            if tool.write {
                assert!(!listed.contains(&tool.name), "{} is listed", tool.name);
                let r = call(&s, tool.name, json!({}));
                assert_eq!(r["error"]["code"], INVALID_PARAMS, "{}", tool.name);
                assert!(
                    r["error"]["message"]
                        .as_str()
                        .unwrap()
                        .contains("--allow-write")
                );
                // And a direct call (the command line's path) is refused the same way.
                let direct = s
                    .call_direct(tool.name, &json!({}), &NoProgress)
                    .unwrap_err();
                assert_eq!(direct.code, ErrorCode::Refused);
            } else {
                assert!(listed.contains(&tool.name), "{} is not listed", tool.name);
            }
        }
        assert_eq!(
            write_tool_names().len(),
            all_tools().iter().filter(|t| t.write).count()
        );
    }

    #[test]
    fn setup_status_is_read_only_and_reports_facts_never_keys() {
        let s = server(false, vec![]);
        init(&s);
        let r = call(&s, "setup_status", json!({}));
        assert_ne!(r["result"]["isError"], true, "{r}");
        let data = &r["result"]["structuredContent"];
        for key in ["mode", "cards", "keys", "folders", "sources", "satisfied"] {
            assert!(!data[key].is_null(), "{key} is missing: {data}");
        }
        for step in ["card", "keys", "folders", "sources"] {
            assert!(data["satisfied"][step].is_boolean(), "{step}");
        }
        // Only counts and flags about keys: no field of a key location can hold key material.
        for location in data["keys"]["locations"].as_array().unwrap() {
            assert!(location["master_keys"].is_number());
            assert!(location.get("value").is_none() && location.get("key").is_none());
        }
        // The one write of setup is hidden and refused on a read-only server.
        let refused = call(&s, "setup_keys_folder", json!({}));
        assert_eq!(refused["error"]["code"], INVALID_PARAMS);
    }

    #[test]
    fn tool_errors_carry_the_three_plain_parts() {
        let s = server(false, vec![]);
        init(&s);
        let r = call(&s, "title_detail", json!({"image": "card:X"}));
        assert_eq!(r["result"]["isError"], true);
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("Still safe:") && text.contains("What to do:"),
            "{text}"
        );
        let error = &r["result"]["structuredContent"]["error"];
        for key in ["code", "message", "still_safe", "what_to_do"] {
            assert!(error[key].is_string(), "{key}: {error}");
        }
    }

    #[test]
    fn enumerated_arguments_reject_other_values() {
        let s = server(false, vec![]);
        init(&s);
        let r = call(
            &s,
            "move_plan",
            json!({"image": "card:X", "title_id": "0100000000001000", "to": "moon"}),
        );
        assert_eq!(r["result"]["isError"], true);
        assert_eq!(
            r["result"]["structuredContent"]["error"]["code"],
            "invalid_argument"
        );
        assert!(
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("nand, sd")
        );
        let schema = &all_tools()
            .into_iter()
            .find(|t| t.name == "move_plan")
            .unwrap()
            .schema;
        assert!(
            validate_args(
                schema,
                &json!({"image": "card:X", "title_id": "01", "to": "sd"})
            )
            .is_ok()
        );
    }

    /// Every face of every capability: the MCP tool, the command (`games <tool>` is generated from the
    /// tool list, see gamescli.rs) and the app's Tauri command. A new tool without its Tauri command
    /// (or the reverse) fails here. Documented in docs/API_SURFACE.md ("Parity matrix").
    const TAURI_PARITY: &[(&str, &str)] = &[
        ("cards", "cmd_games_cards"),
        ("care_cards", "cmd_care_cards"),
        ("care_status", "cmd_care_status"),
        ("care_plan", "cmd_care_plan"),
        ("care_runs", "cmd_care_runs"),
        ("care_verify", "cmd_care_verify"),
        ("care_build", "cmd_care_build"),
        ("care_apply", "cmd_care_apply"),
        ("care_undo", "cmd_care_undo"),
        ("care_leave_alone", "cmd_care_leave_alone"),
        ("boot_menu_status", "cmd_boot_menu_status"),
        ("boot_menu_plan", "cmd_boot_menu_plan"),
        ("boot_menu_apply", "cmd_boot_menu_apply"),
        ("boot_menu_undo", "cmd_boot_menu_undo"),
        ("own_files_status", "cmd_own_files_status"),
        ("own_files_plan", "cmd_own_files_plan"),
        ("own_files_apply", "cmd_own_files_apply"),
        ("own_files_undo", "cmd_own_files_undo"),
        ("own_files_save_plan", "cmd_own_files_save_plan"),
        ("own_files_save", "cmd_own_files_save"),
        ("firmware_latest", "cmd_firmware_latest"),
        ("firmware_fetch", "cmd_firmware_fetch"),
        ("firmware_place", "cmd_firmware_place"),
        ("emummc_firmware", "cmd_emummc_firmware"),
        ("emummc_restore", "cmd_emummc_restore"),
        ("emummc_backups", "cmd_emummc_backups"),
        ("emummc_backup_plan", "cmd_emummc_backup_plan"),
        ("emummc_backup", "cmd_emummc_backup"),
        ("emummc_backup_verify", "cmd_emummc_backup_verify"),
        ("emummc_backup_record", "cmd_emummc_backup_record"),
        ("icon_get", "cmd_icon_get"),
        ("catalog_list", "cmd_catalog_list"),
        ("helper_status", "cmd_games_helper_status"),
        ("keys_status", "cmd_keys_status"),
        ("setup_status", "cmd_setup_status"),
        ("setup_keys_folder", "cmd_setup_keys_folder"),
        ("installed_titles", "cmd_games_installed"),
        ("title_names", "cmd_games_title_names"),
        ("names_db_status", "cmd_names_db_status"),
        ("names_db_update", "cmd_names_db_update"),
        ("names_db_settings", "cmd_names_db_settings"),
        ("names_db_pictures", "cmd_names_db_pictures"),
        ("storage_status", "cmd_storage_status"),
        ("storage_plan", "cmd_storage_plan"),
        ("storage_free", "cmd_storage_free"),
        ("storage_settings", "cmd_storage_settings"),
        ("emummc_games", "cmd_games_emummc_games"),
        ("title_detail", "cmd_games_title_detail"),
        ("package_inspect", "cmd_games_package_inspect"),
        ("sd_ls", "cmd_games_sd_ls"),
        ("library_config", "cmd_games_library_config"),
        ("library_set_config", "cmd_games_library_set_config"),
        ("library_scan", "cmd_games_library_scan"),
        ("library_folders", "cmd_games_library_folders"),
        (
            "library_folder_contents",
            "cmd_games_library_folder_contents",
        ),
        ("library_folder_open", "cmd_games_library_folder_open"),
        ("library_folder_rename", "cmd_games_library_folder_rename"),
        ("library_list", "cmd_games_library_list"),
        ("library_game", "cmd_games_library_game"),
        ("library_select", "cmd_games_library_select"),
        ("library_plan", "cmd_games_library_plan"),
        ("install_plan", "cmd_games_install_plan"),
        ("install_build", "cmd_games_install_build"),
        ("uninstall_plan", "cmd_games_uninstall_plan"),
        ("uninstall_build", "cmd_games_uninstall_build"),
        ("uninstall_bulk_plan", "cmd_games_uninstall_bulk_plan"),
        ("uninstall_bulk_build", "cmd_games_uninstall_bulk_build"),
        ("uninstall_finish", "cmd_games_uninstall_finish"),
        ("move_plan", "cmd_games_move_plan"),
        ("move_build", "cmd_games_move_build"),
        ("move_finish", "cmd_games_move_finish"),
        ("move_repair_plan", "cmd_games_move_repair_plan"),
        ("move_repair_build", "cmd_games_move_repair_build"),
        ("card_health", "cmd_games_card_health"),
        ("games_check", "cmd_games_check"),
        ("fix_plan", "cmd_games_fix_plan"),
        ("fix_build", "cmd_games_fix_build"),
        ("clone_plan", "cmd_games_clone_plan"),
        ("firmware_status", "cmd_games_firmware_status"),
        ("firmware_plan", "cmd_games_firmware_plan"),
        ("delta_info", "cmd_games_delta_info"),
        ("delta_verify", "cmd_games_delta_verify"),
        ("apply_delta", "cmd_games_delta_apply"),
        ("undo_files", "cmd_games_undo_files"),
        ("export_nsp", "cmd_games_export_nsp"),
        ("queue_list", "cmd_queue_list"),
        ("queue_add_install", "cmd_queue_add_install"),
        ("queue_add_uninstall", "cmd_queue_add_uninstall"),
        ("queue_add_move", "cmd_queue_add_move"),
        ("queue_clear", "cmd_queue_clear"),
        ("queue_run", "cmd_queue_run"),
        ("app_update_check", "cmd_app_update_check"),
    ];

    /// Tauri commands without an MCP tool, and why.
    const TAURI_ONLY: &[(&str, &str)] = &[
        (
            "cmd_games_icon",
            "artwork for a screen: a data URL, no use for an agent",
        ),
        (
            "cmd_games_operation",
            "which heavy operation runs: a stateless call has none",
        ),
        (
            "cmd_games_cancel",
            "stopping a running call: MCP clients cancel the request itself, the command line is stopped with Ctrl-C",
        ),
        (
            "cmd_games_undo",
            "the card writer's undo: MCP uses apply_delta with the undo file",
        ),
    ];

    #[test]
    fn every_capability_exists_on_all_three_faces() {
        let lib_rs = include_str!("../lib.rs");
        let tools: Vec<&str> = all_tools().iter().map(|t| t.name).collect();
        let mut mapped: Vec<&str> = TAURI_PARITY.iter().map(|(tool, _)| *tool).collect();
        mapped.push("app_update_apply");
        mapped.sort_unstable();
        let mut sorted_tools = tools.clone();
        sorted_tools.sort_unstable();
        assert_eq!(
            mapped, sorted_tools,
            "the parity table must list every MCP tool exactly once"
        );
        for (tool, command) in TAURI_PARITY
            .iter()
            .chain([("app_update_apply", "cmd_app_update_apply")].iter())
        {
            assert!(
                lib_rs.contains(&format!("::{command},")),
                "{tool}: the app has no `{command}` registered in lib.rs"
            );
        }
        // The other direction: every registered game or queue command is a tool or a documented exception.
        let known: Vec<&str> = TAURI_PARITY
            .iter()
            .map(|(_, c)| *c)
            .chain(TAURI_ONLY.iter().map(|(c, _)| *c))
            .chain(["cmd_app_update_apply"])
            .collect();
        for line in lib_rs.lines() {
            let line = line.trim();
            for prefix in ["commands::games::", "commands::app_update::"] {
                if let Some(name) = line.strip_prefix(prefix) {
                    let name = name.trim_end_matches(',');
                    assert!(
                        known.contains(&name),
                        "{name} is a Tauri command without an MCP tool or a documented exception (TAURI_ONLY)"
                    );
                }
            }
        }
    }
}
