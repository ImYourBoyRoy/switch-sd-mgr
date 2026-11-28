// ./src/api/types.ts
/**
 * UI-facing domain model for game management. These shapes are what the screens render; the real
 * adapter (realApi.ts) normalizes whatever the Rust layer returns into them, and the mock adapter
 * (mockApi.ts) produces them directly. Keep them free of jargon: the UI never shows ids unless asked.
 */

export type StorageKind = "console" | "card";
export type CardRole = "memory_card" | "test_card" | "rcm_loader" | "other";
export type Health = "ok" | "attention" | "problem" | "unknown";
export type PartKind = "base" | "update" | "extra";

export interface CardInfo {
  id: string;
  label: string;
  role: CardRole;
  sizeBytes: number;
  /** Null when the engine has not measured the free space yet (cards are listed without a size check). */
  freeBytes: number | null;
  health: Health;
  /** False for the main card and anything the app must never write. */
  writable: boolean;
  /** Plain-language reason when not writable. */
  reason?: string;
  firmware?: string;
}

export type NameSource = "card" | "online" | "library";

/** How the optional online name list stands (the "Look up game and extra names online" setting and its cached list). */
export interface NamesStatus {
  /** The setting is on. */
  enabled: boolean;
  /** `off`, `not_checked`, `cached`, `fresh`, `checked` or `offline` (the engine's words). */
  state: "off" | "not_checked" | "cached" | "fresh" | "checked" | "offline";
  /** Whole days since the list was last confirmed current. */
  ageDays?: number;
  titlesKnown: number;
  /** The list on this computer changed during this call: names on screen may differ now. */
  changed: boolean;
}

export interface GamePart {
  titleId: string;
  kind: PartKind;
  version: number;
  displayVersion?: string;
  storage: StorageKind;
  sizeBytes: number;
  /** Name for extra content when known (never invented: the card stores none, so it comes from the title list or the library). */
  name?: string;
  /** Where `name` came from: the card's own control data, the optional online title list, or a library file name. */
  nameSource?: NameSource;
  /** Extras: the number shown as "Extra 3" (the id's own index when it has one, else the position in id order). */
  number?: number;
  /** The end of the title id (`…b003`), enough to tell extras apart. */
  shortId?: string;
  /** Updates and extras: the release number (`version >> 16`). */
  release?: number;
  /** Archived part: the console keeps this update or extra's entry but its files are gone (the game itself is fine). */
  archived?: boolean;
}

export type ProblemCode =
  | "content_missing"
  | "needs_newer_system"
  | "ticket_missing"
  | "leftover_records"
  | "extra_without_game"
  | "not_listed"
  | "no_space";

export interface Problem {
  code: ProblemCode;
  /** Optional detail for the Details disclosure. */
  detail?: string;
}

export interface UpdateOffer {
  toVersion: string;
  sizeBytes: number;
  sourceLabel: string;
}

export interface Game {
  id: string;
  name: string;
  publisher: string;
  displayVersion: string;
  /** data: or file URL for the artwork; the UI draws a placeholder when absent. */
  iconUrl?: string;
  sizeBytes: number;
  storage: StorageKind | "both";
  parts: GamePart[];
  update?: UpdateOffer;
  extraMissing: number;
  problems: Problem[];
  lastPlayed?: number;
  /**
   * Archived: the game was uninstalled on the console, which still keeps its entry (it shows greyed out with a
   * download icon). Not a problem: it has no files, no size and no problems, and it is listed apart from the library.
   */
  archived?: boolean;
}

export interface GameDetail extends Game {
  languages: string[];
  ticketCount: number;
}

export interface LibrarySource {
  id: string;
  label: string;
  path: string;
  priority: number;
  enabled: boolean;
  /** Number of game files last seen. */
  files: number;
  reachable: boolean;
}

export type FoundState = "new" | "update" | "extra" | "have" | "problem";

export interface FoundGame {
  id: string;
  name: string;
  publisher: string;
  iconUrl?: string;
  sizeBytes: number;
  state: FoundState;
  /** What adding it brings, in plain words ("The game", "Update 1.2", "3 extra packs"). */
  brings: string[];
  sourceLabel: string;
  problem?: ProblemCode;
}

export type RefusalCode =
  | "damaged"
  | "compressed"
  | "personal_ticket"
  | "unknown_ticket"
  | "missing_keys"
  | "missing_content"
  | "not_a_game"
  | "already_installed"
  | "not_newer"
  | "no_space"
  | "no_ticket_slot"
  | "empty"
  | "card_protected"
  | "already_there"
  | "not_installed"
  | "unsupported_storage"
  | "sd_unavailable"
  | "unproven"
  | "no_direct_write"
  | "export_no_space"
  | "other";

export interface PlanRefusal {
  code: RefusalCode;
  gameName?: string;
  detail?: string;
}

export type WarningCode = "no_base_game" | "needs_newer_system" | "space_unchecked" | "untested" | "other";

export interface PlanWarning {
  code: WarningCode;
  gameName?: string;
  detail?: string;
}

export type PlanKind = "add" | "update" | "remove" | "move" | "fix" | "firmware";

export interface PlanItem {
  gameName: string;
  iconUrl?: string;
  /** Plain words: "The game", "Update 1.2", "Extra pack", "Everything". */
  what: string;
  sizeBytes: number;
}

export interface Plan {
  id: string;
  kind: PlanKind;
  items: PlanItem[];
  bytesAdded: number;
  bytesFreed: number;
  freeAfterBytes: number;
  refusals: PlanRefusal[];
  warnings: PlanWarning[];
  /** True when the plan changes the card (almost always); false for a pure information result. */
  changesCard: boolean;
  /** Needs the one-time permission step on this computer. */
  needsHelper: boolean;
  /** Technical lines for the Details disclosure. */
  details: string[];
  /** The plain-words steps of a longer job, shown before it starts (a move has four). */
  steps?: string[];
  /** The space check shown before an install (needed / free / how far over) when the engine measured it. */
  space?: SpaceCheck;
  /** Set for a removal: every game by name with what it frees, and the check of the folder for NSP copies. */
  removal?: { games: RemovalGame[]; export?: ExportCheck };
}

/** Needed space against free space on the chosen storage; `freeBytes` null means unknown (never blocks). */
export interface SpaceCheck {
  storage: StorageKind;
  neededBytes: number;
  freeBytes: number | null;
  overByBytes: number;
  fits: boolean;
  /** What to leave out to fit, biggest first (ids the screen can deselect). */
  suggestions: Array<{ id: string; name: string; sizeBytes: number }>;
}

export interface ExportCheck {
  planned: boolean;
  dir?: string;
  neededBytes: number;
  freeBytes: number | null;
  overByBytes: number;
  fits: boolean;
}

export interface RemovalGame {
  name: string;
  iconUrl?: string;
  /** Plain words: "Everything", "Update", "Extra content". */
  what: string;
  sizeBytes: number;
  freesBytes: number;
  /** Only the console's leftover entry of an archived game goes: no files, no tickets, no saved progress. */
  archived?: boolean;
  /** Set when this line is one part of a game (an extra or the update) and not the whole game. */
  partKind?: "extra" | "update";
  /** With `partKind`: how many parts this line stands for (default 1). */
  partCount?: number;
}

export interface RemoveItem {
  gameId: string;
  /** `archivedUpdate` and `archivedExtras` are the leftover entries of archived parts only. */
  parts: "everything" | "extras" | "update" | "archivedUpdate" | "archivedExtras";
  /** With `extras`: only these extras (title ids), not all of them. */
  titleIds?: string[];
}

export interface RemoveOptions {
  /** Save a copy of each game as NSP files before anything is removed. */
  exportFirst: boolean;
  exportDir?: string;
}

export interface HelperStatus {
  platformSupported: boolean;
  installed: boolean;
  /** Shown only inside Details. */
  setupCommand?: string;
}

/** How one checked item came out (the "checking for updates" scene settles each tile into one of these). */
export type DiscoveryResult = "current" | "update" | "missing";

/** Something found while loading ("Garden Friends", "Atmosphere 1.12.2"). The loading scenes react to it; the words always say it too. */
export interface Discovery {
  id: string;
  label: string;
  /** For games: "game", "update" or "extra". Free for other scenes. */
  kind?: string;
  result?: DiscoveryResult;
}

export interface JobProgress {
  /** `topic:step` when a loader should only listen to its own topic (for example `health:read`); engine stages without a colon reach every loader. */
  stage: string;
  /** Plain-language sentence. */
  message: string;
  done?: number;
  total?: number;
  /** Running counts by category (absolute, not increments), for example `{ games: 47, updates: 3 }`. */
  found?: Record<string, number>;
  /** Things found since the last event (the scenes keep the most recent ones). */
  discovered?: Discovery[];
}

export interface RunResult {
  undoId?: string;
  summary: string;
  /** Folders the NSP copies of removed games were saved to (when "save a copy first" was on). */
  copies?: string[];
  /** Names of the games a removal took off the card. */
  removed?: string[];
}

export type QueueState = "waiting" | "working" | "ready" | "finishing" | "done" | "attention" | "stopped";

export interface QueueEntry {
  id: number;
  /** Plain words: "Move Treasure Tides to the memory card". */
  what: string;
  cardLabel: string;
  state: QueueState;
  /** The engine's own words for what went wrong, for Details. */
  note?: string;
  attempts: number;
}

export interface QueueOutcome {
  summary: string;
  /** Items that still need attention after the run. */
  attention: number;
}

/** ready: can be put back; undone: already put back; blocked: the card changed since, so it is no longer safe. */
export type UndoStatus = "ready" | "undone" | "blocked";

export interface UndoEntry {
  id: string;
  createdAt: number;
  description: string;
  sizeBytes: number;
  canUndo: boolean;
  status?: UndoStatus;
}

export interface SpaceSlice {
  gameId: string;
  name: string;
  sizeBytes: number;
  storage: StorageKind | "both";
  lastPlayed?: number;
}

export interface Leftover {
  id: string;
  kind: "unused_content" | "empty_folders" | "duplicate_content" | "broken_record";
  sizeBytes: number;
  count: number;
}

export type AdviceKind = "big_unplayed" | "duplicate" | "balance" | "leftovers" | "folders";

export interface Advice {
  id: string;
  kind: AdviceKind;
  gameIds: string[];
  savesBytes: number;
  /** Present when the engine can tidy this up with one click. */
  fixId?: string;
}

export interface SpaceReport {
  totalBytes: number;
  freeBytes: number;
  slices: SpaceSlice[];
  leftovers: Leftover[];
  advice: Advice[];
}

export type Severity = "ok" | "info" | "advice" | "warning" | "problem";

/** Codes the app has a one-line sentence for; the engine may report others (shown from its own text). */
export type FindingCode =
  | "files_ok"
  | "archive_bits"
  | "folders_leftover"
  | "content_unused"
  | "records_broken"
  | "space_low"
  | "protected_card"
  | "system_software_old";

export interface HealthFinding {
  id: string;
  code: string;
  severity: Severity;
  count?: number;
  /** Present when a safe one-click fix exists and the engine can apply it. */
  fixId?: string;
  /** The engine's three plain sentences, shown as written. */
  title?: string;
  whatHappened?: string;
  stillSafe?: string;
  whatToDo?: string;
  /** Technical lines for the Details disclosure. */
  details?: string[];
  bytes?: number;
  /** The engine knows a safe automatic fix, even if this app cannot run it yet. */
  safeFix?: boolean;
  /** For `half_moved_game`: the games whose move was left half done (each can be repaired on its own). */
  repairGameIds?: string[];
}

export type OverallHealth = "good" | "attention" | "problem";

export interface HealthReport {
  overall: OverallHealth;
  headline?: string;
  findings: HealthFinding[];
  /** What could not be checked, in plain words. */
  notChecked: string[];
}

export interface FirmwareInfo {
  /** For example "23.5.0"; null when it could not be read. */
  installed: string | null;
}

export interface FirmwarePlanSummary {
  filesToAdd: number;
  bytesToAdd: number;
  filesToRemove: number;
  /** Plain-words problems (missing or damaged files). */
  problems: string[];
}

export type ErrorKind =
  | "card_removed"
  | "no_space"
  | "damaged"
  | "needs_newer_system"
  | "personal_ticket"
  | "helper_missing"
  | "busy"
  | "cancelled"
  | "protected"
  | "unsupported"
  | "card_changed"
  | "move_back"
  | "removal_final"
  | "export_failed"
  | "not_found"
  | "keys_missing"
  | "refused"
  | "io"
  | "path_not_allowed"
  | "invalid"
  | "update_offline"
  | "update_refused"
  | "update_stale"
  | "update_failed"
  | "clone_main_card"
  | "clone_same_card"
  | "sources_failed"
  | "sources_invalid"
  | "setup_failed"
  | "unknown";

export interface UiError {
  kind: ErrorKind;
  /** Raw text for the Details disclosure and the log. */
  detail?: string;
  /** Name of the thing involved (game, card). */
  subject?: string;
  /** The engine's own hint (for the permission step: the one-time setup command). */
  hint?: string;
}

export type Unsubscribe = () => void;

/** Where this copy of the app lives decides whether it can replace itself. */
export type InstallKind = "portable" | "package" | "read_only" | "unsupported_platform";

/** The app's own update (Settings, "Updates"). `unavailable` means this build has no such command. */
export interface AppUpdateInfo {
  state: "unavailable" | "current" | "available";
  currentVersion: string;
  latestVersion?: string;
  newer: boolean;
  notes?: string;
  publishedAt?: string;
  releasesUrl?: string;
  asset?: string;
  hasChecksums: boolean;
  install: { kind: InstallKind; canUpdateItself: boolean; reason?: string; whatToDo?: string };
}

export interface AppUpdateResult {
  /** False when the program was already the newest. */
  updated: boolean;
  from?: string;
  to?: string;
  restartRequired: boolean;
  verifyHint?: string;
  previousKeptAs?: string;
}

/** One way out of a half-done move, named by where the game ends up. */
export interface RepairChoice {
  /** The engine's own name: keep-on-console, finish-move-to-card, keep-on-card or finish-move-to-console. */
  id: string;
  /** Where the game ends up. */
  endsOn: StorageKind;
  /** True when the game's files are copied to finish the move; false when the extra copy is simply removed. */
  finishes: boolean;
  /** The engine's sentence about this choice, shown under Details. */
  engineSummary: string;
  /** The review shown before anything happens; its id is what `runPlan` runs. */
  plan: Plan;
}

/** A game whose move was left half done, with the two ways out. The card cannot tell which way the move was heading. */
export interface RepairPlan {
  gameId: string;
  gameName: string;
  iconUrl?: string;
  /** Where the console's records say the game is. */
  recordedOn: StorageKind;
  /** What the engine saw (shown under Details, as written). */
  evidence: string[];
  note?: string;
  choices: RepairChoice[];
}

// ---- Clone to a new SD card (read-only plan; docs/API_SURFACE.md "Clone to a new SD card") --------

export type CloneLayoutId = "A" | "B" | "C";

/** Where the clone would go: nowhere yet, a card that is plugged in (by its card id), or just a size to plan for. */
export type CloneDestination = { kind: "none" } | { kind: "card"; cardId: string } | { kind: "size"; bytes: number };

/** What the screen asks the engine. `keep` omitted means the engine's own defaults. */
export interface CloneRequest {
  /** The id of the card to copy from (the main card is allowed here; it is only read). */
  source: string;
  destination: CloneDestination;
  layout?: CloneLayoutId;
  /** Category ids to carry; omitted: the defaults. */
  keep?: string[];
  /** Application ids of games on the memory card to leave out. */
  skipGames: string[];
  /** Folders (paths from the card's root) to leave out. */
  skipFolders: string[];
  marginPercent?: number;
  clusterKib?: number;
}

export interface CloneItemChild {
  path: string;
  bytes: number;
  count: number;
  skipped: boolean;
}

export interface CloneItem {
  id: string;
  /** `emummc_game` is a game on console storage inside the emuMMC: never selectable on its own. */
  kind: "folder" | "game" | "emummc_game" | "files";
  label: string;
  path: string | null;
  applicationId?: string;
  bytes: number;
  count: number | null;
  selectable: boolean;
  skipped: boolean;
  children: CloneItemChild[];
  hasUpdate?: boolean;
  dlcCount?: number;
}

export interface CloneCategory {
  id: string;
  label: string;
  explanation: string;
  bytes: number;
  count: number | null;
  files: number;
  sizeKnown: boolean;
  present: boolean;
  selectable: boolean;
  selectedByDefault: boolean;
  selected: boolean;
  selectedBytes: number;
  skippedBytes: number;
  requires: string[];
  carriedBy: CloneLayoutId[];
  unavailableReason: string | null;
  items: CloneItem[];
  moreCount: number;
  moreBytes: number;
  /** Per-category facts: for the emuMMC the system software, the games on console storage and the saves. */
  details: Record<string, unknown>;
}

export interface CloneFit {
  neededBytes: number;
  freeBytes: number | null;
  overByBytes: number | null;
  /** Null until a destination is given. */
  fits: boolean | null;
  /** The engine's plain sentence, for example "Too much space needed: ... over by 4.3 GB". */
  reason: string | null;
  minimumNeededBytes: number;
}

export interface CloneDeselect {
  kind: "category" | "game" | "folder";
  /** A category id, an application id or a folder path. */
  id: string;
  label: string;
  category: string;
  freesBytes: number;
}

export interface CloneLayout {
  id: CloneLayoutId;
  name: string;
  label: string;
  plainSummary: string;
  available: boolean;
  unavailableReason: string | null;
  recommended: boolean;
  carries: string[];
  doesNotCarry: string[];
  fit: CloneFit;
  warnings: string[];
  deselectToFit: CloneDeselect[];
}

export interface CloneSource {
  kind: "card" | "folder" | "image";
  label: string | null;
  sizeBytes: number | null;
  isMainCard: boolean;
  hasEmummc: boolean;
  emummcKind: "partition" | "file" | "unknown" | null;
  emummcBytes: number | null;
  systemSoftware: string | null;
  usedBytes: number;
  files: number;
}

export interface CloneDestinationInfo {
  kind: "none" | "card" | "size" | "image";
  label: string | null;
  sizeBytes: number | null;
  note: string | null;
}

export interface CloneRefusal {
  /** `does_not_fit` is the space case; the others are shown as the engine words them. */
  code: string;
  message: string;
}

export interface ClonePlan {
  source: CloneSource;
  destination: CloneDestinationInfo;
  layouts: CloneLayout[];
  categories: CloneCategory[];
  selection: {
    /** The chosen layout; null until the person chooses one. */
    layout: CloneLayoutId | null;
    /** The layout the categories describe: the chosen one, else the recommended one. */
    viewedLayout: CloneLayoutId;
    keep: string[];
    skipGames: string[];
    skipFolders: string[];
  };
  /** What to leave out to make the viewed layout fit, smallest sufficient first. */
  deselectToFit: CloneDeselect[];
  /** True only when a layout and a destination are chosen, nothing is refused and it fits. The Clone button follows this. */
  executable: boolean;
  refusals: CloneRefusal[];
  warnings: string[];
  notes: string[];
  planHash: string;
}
