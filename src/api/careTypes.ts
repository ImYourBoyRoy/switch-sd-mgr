// ./src/api/careTypes.ts
/**
 * The JSON of the card-care commands (docs/API_SURFACE.md "Card care"), as the engine sends it. The My SD screen reads these shapes directly:
 * the engine already decides the states and the plain codes, so there is nothing to translate except words (the screen's `t()` strings keyed
 * by the codes). Versions are strings; `null` means "could not be found out".
 */

export type CareKind = "switch_card" | "blank" | "needs_format" | "data_card" | "rcm_loader" | "not_mounted";

export interface CareAtmosphereFacts {
  folder: boolean;
  package3: boolean;
  version: string | null;
  supports_up_to: string | null;
  read_from: string;
}

export interface CareHekateFacts {
  folder: boolean;
  present: boolean;
  version: string | null;
  read_from: string;
}

/** The card's emuMMC as its own files say: `partition` (its own partition), `files` (stored as files on the card), `config_only` or none, and what can be done with it. */
export interface CareEmummcFacts {
  kind: string | null;
  enabled: boolean | null;
  /** For an emuMMC stored as files that adds up: how many parts, how long each is and how much storage they hold. */
  files?: { parts: number; segment_bytes: number; storage_bytes: number } | null;
  /** Why an emuMMC that is there cannot be used (a layout code such as `gap` or `wrong_size`); null when it can. */
  problem?: string | null;
  /** The Nintendo folder the emuMMC is paired with exists. */
  nintendo_present?: boolean | null;
  /** `list_games`, `install_games`, `update_system`, `restore_image`; empty when it cannot be used. */
  can?: string[];
}

/** Where a card's games live and what the app may do with them (`core::cardgames`). */
export interface CareGamesFacts {
  /** `emummc`, `sysnand` or `unknown`. */
  home: string;
  can_list: boolean;
  can_change: boolean;
  can_install: boolean;
  emummc_usable: boolean;
  emummc_nintendo_present?: boolean | null;
  emummc_problem?: string | null;
  sysnand_files: number;
  sysnand_bytes: number;
  /** Set only when the games cannot be changed. */
  why?: { what_happened: string; still_safe: string; what_to_do: string } | null;
}

export interface CareCardFacts {
  atmosphere: CareAtmosphereFacts;
  hekate: CareHekateFacts;
  hbmenu: boolean;
  emummc: CareEmummcFacts | null;
  firmware_folder: { present: boolean; nca_files: number; bytes: number };
  games?: CareGamesFacts;
  /** `card_file`, `workspace`, `environment` or `home_folder`; null when no keys file was found. Never a key. */
  keys_source?: string | null;
  /** A short code for the console the keys belong to (a hash, never the key). */
  console_fingerprint?: string | null;
}

export interface CareCard {
  /** `card:LABEL`, or null when the card has no label. */
  id: string | null;
  label: string | null;
  device: string;
  mount: string | null;
  size_bytes: number;
  total_bytes: number | null;
  free_bytes: number | null;
  role: string;
  kind: CareKind;
  evidence: string[];
  is_main: boolean;
  writable: boolean;
  writable_reason: string | null;
  readable: boolean;
  facts: CareCardFacts | null;
  looked_at: string;
}

export interface WriteLock {
  main_card_write_allowed: boolean;
  main_card_label: string;
  note: string;
}

export interface CareCardsView {
  looked_at: string;
  write_lock: WriteLock;
  cards: CareCard[];
}

export type OnlineStateName = "checked" | "partial" | "limited" | "offline" | "cached" | "not_checked";

export interface OnlineState {
  state: OnlineStateName;
  checked_at: string | null;
  age_seconds: number | null;
  requests: number;
  failed: number;
  notes: string[];
  message: string;
  /** When a host asked to be left alone: the time before which it is not asked again (RFC 3339). */
  limited_until: string | null;
  limited_host: string | null;
}

export type StartUpStatus = "current" | "behind" | "ahead" | "unknown_version" | "latest_unknown" | "not_on_card";

/** One file of Hekate's set that is older than (or differs from) the newest release (`start_up.hekate.set.old`). */
export interface HekateOldFile {
  /** Below the card root: `bootloader/sys/nyx.bin`, `hekate_ctcaer_6.3.1.bin`, ... */
  path: string;
  /** `start_up_copy` (Hekate's own copy), `restart_copy` (the copy Atmosphere restarts into), `extra_copy` (an old copy in the main folder), `menu` (Nyx) or `support_file`. */
  part: "start_up_copy" | "restart_copy" | "extra_copy" | "menu" | "support_file";
  /** The version the file carries, when it carries one. */
  found: string | null;
  /** The version the newest release has for this part. */
  newest: string | null;
  /** `version` (its own stamp is lower), `files` (it differs from the release's file) or `missing`. */
  how: "version" | "files" | "missing";
}

/** Every copy of Hekate that matters, judged against the newest release by the engine (docs/DESIGN_SD_CARE.md section 33). */
export interface HekateSet {
  /** `current` (every copy agrees), `behind` (a file is old) or `not_checked` (no newest release to compare with). */
  state: "current" | "behind" | "not_checked";
  /** `files` (the release's file list was compared byte for byte) or `versions` (version stamps only). */
  proof: "files" | "versions";
  newest: string | null;
  newest_nyx: string | null;
  nyx: string | null;
  /** The lowest version among the card's Hekate payload copies. */
  oldest: string | null;
  copies: number;
  menu_checked: boolean;
  old: HekateOldFile[];
}

export interface StartUpItem {
  status: StartUpStatus;
  installed: string | null;
  latest: string | null;
  supports_up_to: string | null;
  latest_supports_up_to: string | null;
  /** Hekate only: every file of Hekate, judged by the engine. Absent for Atmosphere. */
  set?: HekateSet;
  /** The card's record says "leave this one alone": it is not counted as behind and "Make this card current" skips it. */
  left_alone: boolean;
}

export interface FirmwareVerdict {
  code: "unknown_latest" | "unknown_support" | "up_to_date" | "update_ready" | "no_installed_version" | "ahead_of_support" | "stay_on" | string;
  message: string;
  stay_on: string | null;
  official_latest: string | null;
  have: string | null;
  wanted: string | null;
  supported_max: string | null;
  supported_now: string | null;
  limited_by: "atmosphere" | "hekate" | null;
  recommended: string | null;
  start_up_update_first: boolean;
  folder_missing: boolean;
}

export type AppState = "current" | "behind" | "not_installed" | "different" | "version_unknown" | "latest_unknown" | "ahead" | "by_hand";

export interface AppIconRef {
  kind: "nro" | "catalog" | "monogram";
  path: string | null;
  name: string | null;
  letter: string;
}

export interface CareApp {
  id: string;
  name: string;
  summary: string | null;
  category: string | null;
  author: string | null;
  license: string | null;
  project_url: string | null;
  kind: "app" | "overlay" | "module" | "payload";
  status: AppState;
  installed: { version: string | null; read_from: string; path: string | null } | null;
  latest: { version: string; from: "appstore" | "github"; updated: string | null } | null;
  origins: Array<{ kind: "builtin" | "appstore" | "github" | "file"; name: string | null }>;
  tracked_by: "record" | "libget" | null;
  recommended: boolean;
  /** The card's record says "leave this one alone" (it is then counted in `apps.counts.left_alone`, not as behind). */
  left_alone: boolean;
  icon: AppIconRef;
  reason: { code: string; message: string };
}

export interface CareApps {
  state: "ok" | "not_read";
  catalogue: { available: boolean; from: "appstore" | "mirror" | null; packages: number };
  counts: { current: number; behind: number; not_installed: number; unknown: number; ahead: number; by_hand: number; left_alone: number };
  truncated: boolean;
  items: CareApp[];
}

export interface CareIssue {
  code: string;
  category: "missing" | "out_of_date" | "attention" | "unknown" | "info";
  severity: "info" | "advice" | "warning" | "problem";
  item: string;
  what_happened: string;
  still_safe: string;
  what_to_do: string;
}

export interface CareSummary {
  out_of_date: number;
  missing: number;
  unknown: number;
  attention: number;
  problems: number;
  apps_behind: number;
  apps_not_installed: number;
  plan_hint: "make_current" | "set_up" | "needs_format" | "nothing" | "look_only";
}

export interface CareRecordItem {
  id: string;
  version: string | null;
  installed_at: string | null;
  /** How many files the record names for it. */
  files: number;
  left_alone: boolean;
}

export interface CardStatus {
  card: CareCard;
  start_up: { atmosphere: StartUpItem; hekate: StartUpItem };
  firmware: {
    installed: string | null;
    installed_note: string | null;
    /** What the card's firmware folder holds, counted without opening a file (the folder Daybreak installs from). */
    folder: { present: boolean; nca_files: number; other_files: number; bytes: number };
    folder_version: string | null;
    verdict: FirmwareVerdict;
    /** The card's record says to leave the firmware alone: it is not counted as behind. */
    left_alone: boolean;
  };
  /** The card's own record of what this app put there (firmware included, as `system_software`). */
  record: { state: string; items: CareRecordItem[] };
  contents: { themes: Array<{ title_id: string }>; themes_switched_off: number; theme_guard: boolean } | null;
  apps: CareApps;
  issues: CareIssue[];
  summary: CareSummary;
}

export interface CareStatusView {
  looked_at: string;
  write_lock: WriteLock;
  online: OnlineState;
  cards: CardStatus[];
}

export interface CareStatusRequest {
  /** `card:LABEL` of one attached card. */
  card: string;
  /** Look again: ask the online sources. */
  refresh: boolean;
  /** Also read the console software inside the card's emuMMC (slower; needs the console keys). */
  deep?: boolean;
}

export interface IconRequest {
  kind: "nro" | "catalog" | "boot";
  card?: string;
  path?: string;
  name?: string;
  network?: boolean;
}

export interface IconView {
  kind: string;
  key: string | null;
  found: boolean;
  data_url: string | null;
  source: "cache" | "card" | "catalog";
  reason: string | null;
}

// ---- Make this card current (docs/API_SURFACE.md "Card care, writing") ------------------------------------------------------------

export interface CarePlanTheme {
  title_id: string;
  name: string | null;
}

export type CarePlanStepKind = "startup" | "app" | "system" | "cleanup";
/** `place`: firmware put in the card's firmware folder (nothing on the console changes until the person runs Daybreak). */
/** `place`: firmware put in the firmware folder (Daybreak route); `emummc_update`: installed into the card's emuMMC offline. */
/** `remove`: an app taken off the card (its program files only; its settings and saves stay). */
export type CarePlanAction = "update" | "install" | "place" | "emummc_update" | "quarantine" | "remove" | "none";

/** A layout move: the newest package keeps the app somewhere else than where the card has it, so its files go to the new place and the one old program file is removed (saved first; Undo puts it back). */
export interface CarePlanMove {
  item: string;
  name: string;
  /** The old program file, removed after the new files are written and read back. */
  from: string;
  /** The package's program file at its new place. */
  to: string;
  /** The folder the app now lives in (`switch/Checkpoint/`). */
  folder: string;
  /** How the old file was proven to be this app: the card's own record of the install, or the name inside the file. */
  proof: "record" | "nacp";
  why: string;
  /** The whole move in one sentence (English, for the command line and agents; the app words it from the parts). */
  text: string;
}

export interface CarePlanStep {
  order: number;
  id: string;
  name: string;
  kind: CarePlanStepKind;
  action: CarePlanAction;
  from: string | null;
  to: string | null;
  /** The download's size as the host reports it. */
  bytes: number | null;
  origin: { kind: "builtin" | "appstore" | "github"; repo: string | null; name: string | null; host: string } | null;
  /** What the download proves itself with. */
  proof: "sha256" | "md5" | "none" | null;
  asset: string | null;
  note: string | null;
  themes: CarePlanTheme[];
  recorded_files: number;
  /** The exact net file list: only the files this step really adds or replaces (settings the person owns are kept and not listed). */
  changes: CarePlanChange[];
  /** How many files change (`changes` may be shorter for a very large package). */
  changes_total: number;
  /** The layout move of an app update (empty when the app already lives where its newest package puts it). */
  moves: CarePlanMove[];
  /** The ids of the things that need this step (empty: it is a choice of its own). The Home Menu themes follow Atmosphere (or the firmware). */
  required_by: string[];
  /** A removal only: the settings and saves that stay on the card (the first 80, as paths below the card root; a path ending in "/" is a folder). */
  kept?: string[];
  /** A removal only: how many settings and saves stay (`kept` may be shorter). */
  kept_total?: number;
  /** Why, in plain words, when `required_by` is not empty. */
  why: string | null;
}

/** One thing the review lets the person tick or untick (`care_plan` `choices`): everything on the card that is behind, whatever this plan includes. */
export interface CarePlanChoice {
  /** `atmosphere`, `hekate`, an app's id or `system_software`. */
  id: string;
  name: string;
  kind: "startup" | "app" | "system";
  from: string | null;
  to: string | null;
  /** Ticked in this plan. */
  selected: boolean;
  /** Not planned: this time, or because the card's record says so (`left_alone_saved`). Never ticked. */
  left_alone: boolean;
  left_alone_saved: boolean;
  /** Cannot be unticked while the things in `required_by` are in the plan. */
  locked: boolean;
  required_by: string[];
  why: string | null;
  /** The order of the card's version and the newest one cannot be proven (or the card's cannot be read): "update everything" never ticks it; it is the person's own choice. */
  unordered: boolean;
  /** False when the engine tried to plan it and could not: it is not offered as a tick and is shown once as "not updated" with `skipped` (the three plain parts). */
  applicable: boolean;
  skipped: CarePlanNote | null;
}

export interface CarePlanChange {
  path: string;
  action: "create" | "replace" | "remove";
}

/** A finding in the engine's own three plain parts. */
export interface CarePlanNote {
  code: string;
  item: string | null;
  name: string | null;
  what_happened: string;
  still_safe: string;
  what_to_do: string;
  /** Present when the person may choose to replace this app with the newest known good build (the app's id): the version cannot be proven older, so the engine kept it and offers the choice. */
  replace_id?: string;
  /** A plain sentence about the file dates (a clue only, never proof). */
  clue?: string;
}

/** The firmware a plan puts in the card's firmware folder, and what happens next on the console. */
export interface CareFirmwarePlan {
  /** `emummc`: installed into the card's emuMMC offline (the card only has to go back in the console); `folder`: the files go in the firmware folder and Daybreak installs them. */
  route?: "emummc" | "folder";
  version: string;
  asset: string;
  bytes: number | null;
  host: string;
  repo: string;
  folder: string;
  /** Files already in the folder that the new set replaces (each saved first; Undo puts them back); every file in it when the person approved emptying it. */
  replaces_files: number;
  /** The person approved emptying the folder: every file in it is saved first and removed. */
  empties_folder?: boolean;
  /** Things in the folder that are not system update files: never touched. */
  left_alone: number;
  /** The checks the download passes before a file reaches the card, in order. */
  checks: Array<"checksum" | "archive" | "contents" | "space">;
  /** False: only the card's files change; the console changes when the person runs Daybreak. */
  console_changes: boolean;
  /** The plain steps to finish on the console (the app shows them in its own words). */
  daybreak: string[];
}

export interface CarePlan {
  plan_hash: string;
  card: string;
  executable: boolean;
  sentence: { updates: number; adds: number; /** How many apps the plan takes off the card (absent: counted from the steps). */ removes?: number; /** A removal: how many bytes it frees. */ freed_bytes?: number; /** How many of the updates move an app into its own folder. */ moves: number; bytes: number; themes_switched_off: number; /** The firmware version the plan puts in the firmware folder. */ system: string | null; themes_because: "atmosphere" | "system_software"; text: string };
  steps: CarePlanStep[];
  /** Everything that can be ticked or unticked for this card; plan again with `items` set to the ids that stay ticked. */
  choices: CarePlanChoice[];
  /** Every layout move of this plan (also on the step of its app). */
  moves: CarePlanMove[];
  downloads: Array<{ item: string; name: string; host: string; bytes: number | null; proof: "sha256" | "md5" | "none" }>;
  themes: CarePlanTheme[];
  space: { needed_bytes: number; free_bytes: number | null; over_by_bytes: number; fits: boolean; estimate: boolean };
  left_out: CarePlanNote[];
  kept: { left_alone: number; current: number };
  refusals: CarePlanNote[];
  warnings: CarePlanNote[];
  /** Present when the plan puts firmware in the card's firmware folder. */
  firmware: CareFirmwarePlan | null;
  games: { separate: boolean; note: string };
  undo: { kept_on: string; until: string };
  card_identity: { label: string; size_bytes: number; model: string | null };
  online: OnlineState;
  looked_at: string;
}

export interface CarePlanRequest {
  /** `card:LABEL` of the card. */
  card: string;
  /** Look again first: ask the online sources for the newest versions and the downloads. */
  refresh?: boolean;
  /** Only these things (`atmosphere`, `hekate`, `system_software` or an app's id). Left out: everything on the card that is behind. */
  items?: string[];
  include_missing_startup?: boolean;
  include_recommended?: boolean;
  leave_alone?: string[];
  /** Apps (ids) the person chose to replace with the newest known good build, where their version cannot be proven: each file is saved first and Undo puts it back. */
  replace?: string[];
  /**
   * Apps (ids) to take OFF the card. Never the same id as in `items` or `replace` (the engine refuses that as `remove_and_change`). A removal plan names each file it takes
   * off and the settings and saves that stay; the files are saved first and Undo puts them back. With `remove` and no `items`, only the removals are planned.
   */
  remove?: string[];
  /**
   * Card tidy-ups to plan (Card health): `static_patches` (the old signature patches; the other patch folders stay) and `empty_folders` (the empty folders on the memory card).
   * Like `remove`, with no `items` only these are planned; the plan lists them as steps with the same ids, and Undo puts them back.
   */
  tidy?: string[];
  /** null or left out: switch the Home Menu themes off when Atmosphere is updated. */
  switch_off_themes?: boolean | null;
  allow_unproven?: boolean;
  /** With `system_software`: `folder` always puts the files in the firmware folder; left out, an emuMMC partition takes the offline emuMMC route. */
  system_route?: "auto" | "folder";
  /** With `system_software`: approve emptying the card's firmware folder first (every file saved first; Undo puts each back). Without it a folder that holds anything is refused. */
  replace_firmware_folder?: boolean;
}

/** `careLeaveAlone`: remember (or with `stop` forget) "leave this one alone" in the card's own record; the old record is saved first and Undo puts it back. */
export interface CareLeaveAloneRequest {
  card: string;
  item: string;
  stop?: boolean;
  dry_run?: boolean;
}

export interface CareLeaveAloneView {
  card: string;
  item: string;
  name: string;
  leave_alone: boolean;
  /** False when it already was that way: nothing was written. */
  changed: boolean;
  dry_run: boolean;
  undo_id: string | null;
  summary: string;
}

export interface CareVerifiedItem {
  id: string;
  name: string;
  expected: string | null;
  found: string | null;
  /** `removed` / `still_there`: an app a removal took off the card (or one the check still finds). */
  state: "current" | "ahead" | "behind" | "unknown" | "missing" | "removed" | "still_there";
}

export interface CareVerifyView {
  run: string;
  state: string;
  card: string;
  verify: { checked: number; ok: number; mismatches: Array<{ path: string; problem: string }> };
  items: CareVerifiedItem[];
  now_current: boolean;
  summary: string;
}

export interface CareApplyView {
  plan_hash: string;
  card: string;
  /** The id to hand to `careUndo`. */
  undo_id: string;
  run: string;
  resumed: boolean;
  files_written: number;
  files_removed: number;
  themes_switched_off: number;
  bytes_written: number;
  verify: CareVerifyView;
  /** The emuMMC route of the firmware, applied after the card's files (absent when the plan had none). */
  emummc?: { target: string; delta: string; undo_file: string | null; undo_confirm: string | null; verified: { ok: boolean }; summary: string } | null;
  summary: string;
}

export interface CareUndoView {
  run: string;
  card: string;
  state: "undone" | "rolled_back";
  files_restored: number;
  files_removed: number;
  themes_switched_on: number;
  /** The run had also updated the card's emuMMC, and that was put back FIRST (the emuMMC is on its older firmware again). */
  system_software_put_back?: boolean;
  summary: string;
}

export interface CareRunSummary {
  run: string;
  plan_hash: string;
  card: string;
  state: string;
  started_at: string;
  finished_at: string | null;
  files_changed: number;
  themes_switched_off: number;
  can_undo: boolean;
  /** The run also put firmware into the card's emuMMC: `writing` (the writer started, no result yet), `applied`, `not_changed` (the step stopped before anything was written) or `undone`. Null for a run of files only. */
  system_software?: "writing" | "applied" | "not_changed" | "undone" | null;
  system_software_target?: string | null;
}

export interface CareRuns {
  card: string;
  runs: CareRunSummary[];
  unfinished: Array<{ run: string; plan_hash: string; started_at: string | null }>;
}
