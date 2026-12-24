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
  /** True for the card labelled as the owner's main card, whether or not the app may write it. */
  isMain?: boolean;
  firmware?: string;
}

export type NameSource = "card" | "online" | "library";

/** What happened, what is still safe, what to do: the engine's three plain sentences. */
export interface PlainThree {
  whatHappened: string;
  stillSafe: string;
  whatToDo: string;
}

/** Where a card's games live: in an emuMMC (the app can change them), in the console's own storage (`sysnand`: the app can only show them) or nowhere it can place. */
export type GamesHome = "emummc" | "sysnand" | "unknown";

/** Where the keys a card is read with came from (the engine's words; never a key). */
export type KeysSource = "card_file" | "workspace" | "environment" | "home_folder";

/** The card's games capability: one truth from the engine (`facts.games`), read by every screen that offers to change a game. */
export interface CardGames {
  home: GamesHome;
  canList: boolean;
  /** Move, remove a game, its update or its extras, repair a move. False for games in the console's own storage. */
  canChange: boolean;
  /** Add games and updates (through the card's usable emuMMC). */
  canInstall: boolean;
  emummcUsable: boolean;
  /** Why the games cannot be changed, in the three plain parts; null when they can. */
  why: PlainThree | null;
  /** Game files in the card's own Nintendo folder, and the bytes they use. */
  sysnandFiles: number;
  sysnandBytes: number;
  keysSource: KeysSource | null;
  /** A short code for the console the keys belong to (never the key). */
  consoleFingerprint: string | null;
}

/**
 * The Game names database: a public list of game names and pictures, downloaded as one file and kept up to date (the engine's `names_db_status`).
 * A name the card itself holds always wins over it; it only names games the card could not name.
 */
export interface NamesDb {
  /** `not_downloaded` (nothing on this computer yet) or `ready`. */
  state: "not_downloaded" | "ready";
  /** How many titles with a name the list holds. */
  entries: number;
  /** How many of them have a picture listed, and how many of those are kept on this computer. */
  picturesListed: number;
  picturesCached: number;
  /** When this computer got the list it holds, and when it was last confirmed current (ISO). */
  updatedAt?: string;
  checkedAt?: string;
  /** Whole days since the list was last confirmed current. */
  ageDays?: number;
  /** About how many megabytes a download is. */
  downloadMegabytes: number;
  /** "Keep it up to date": the app looks once a day when it starts. On by default. */
  keepUpToDate: boolean;
  /** "Also fetch pictures for games the card cannot show". Off by default: fetching a picture tells the image host which game is looked at. */
  fetchPictures: boolean;
  /** An automatic look is due now. */
  autoCheckDue: boolean;
  /** The last look worked (false: it did not; undefined: none yet). */
  lastAttemptOk?: boolean;
}

/** What a look at the list did. */
export type NamesDbResult = "downloaded" | "updated" | "up_to_date" | "offline" | "not_asked" | "not_due";

export interface NamesDbUpdate {
  result: NamesDbResult;
  /** The list changed: names and pictures on screen may differ now. */
  changed: boolean;
  /** Why nobody answered, when `result` is `offline`. */
  note?: string;
  status: NamesDb;
}

/** The games the card's emuMMC keeps in its own storage (read only; a SysNAND card's own games are listed apart). */
export interface EmummcGames {
  /** The section applies to this card (its own games are in the console's own storage and it has an emuMMC). */
  applicable: boolean;
  readable: boolean;
  firmware?: string;
  games: Game[];
  /** Games its list records as stored on the memory card (no files in the emuMMC), not listed. */
  recordedOnCard: number;
  why?: PlainThree;
}

/** The key file a card is read with, as Settings shows it: where it came from and which console it belongs to (never the key). */
export interface KeyFile {
  found: boolean;
  source: KeysSource | null;
  consoleFingerprint: string | null;
  /** The newest key generation the file has keys for (hex digits, for example `12`). */
  newestGeneration?: string;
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
  | "base_unreadable"
  | "base_not_on_card"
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
  /** Still being read: the name, picture and version are not known yet (the row shows a stand-in and placeholders for just those). */
  pending?: boolean;
  /** A row drawn from the console's list before the read is over: its size and status are not known yet either. */
  partial?: boolean;
  /** False when the card has the game's files but nothing could read its name: the row says "Name not known yet" and the details say why (`nameReason`). */
  nameKnown?: boolean;
  nameReason?: string;
  /** Where the picture came from: the game's own control data on the card, or the Game names database (only when the card has none and the person allowed it). */
  iconSource?: "card" | "database";
  /** Where the name came from (the card's own control data wins; the database names only what the card could not). */
  nameSource?: NameSource;
  /** Why the game's main part is not shown in full, in plain words with what to do (a newer key file is needed, or the card holds only its update and extras). */
  baseReason?: string;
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

// ---- The game library (one row per game; see docs/API_SURFACE.md "Game library") --------------------------------------

/** What a library folder is for: only `games` folders are scanned for packages. */
export type FolderPurpose = "games" | "firmware" | "apps" | "themes";
/** In words on screen: ready, never looked in, paused, can't be reached, or a folder for another screen. */
export type FolderState = "ready" | "not_scanned" | "paused" | "unreachable" | "not_scanned_here";

export interface LibraryFolderCounts {
  files: number;
  games: number;
  updates: number;
  extras: number;
  damaged: number;
}

export interface LibraryFolder {
  /** The folder's label: unique, and what rows say as "found in folder X". */
  id: string;
  label: string;
  path: string;
  purpose: FolderPurpose;
  /** False = paused (kept in the list, not scanned, its games not listed). */
  enabled: boolean;
  priority: number;
  state: FolderState;
  /** Whether the folder answered just now; null when it was not asked. */
  reachable: boolean | null;
  /** Unix seconds the index was last brought up to date; null when nothing is indexed for the folder. */
  lastScan: number | null;
  counts: LibraryFolderCounts;
  /** What the files the index holds for the folder add up to, in bytes. Absent from an engine that does not say. */
  sizeBytes?: number;
  /** Free and total space of the drive the folder is on; null when the folder did not answer or the system could not say. */
  freeBytes?: number | null;
  totalBytes?: number | null;
  /** The folder looks different from when it was last looked through (something added or removed at its top or one level down); null when that cannot be told. */
  changed?: boolean | null;
}

// ---- What is inside one games folder (the folder manager's Contents window) --------------------------------------------

/** One row is a title a package holds, or a file the scan could not identify. */
export type FolderContentKind = "base" | "update" | "extra" | "unrecognised";
export type FolderContentFilter = "all" | "games" | "updates" | "extras" | "unrecognised";
export type FolderContentSort = "name" | "size" | "version";
/** Why a file is not recognised, in a code the screen puts in words. */
export type FolderContentReason = "damaged" | "needs_keys" | "not_a_game";

export interface FolderContentRow {
  /** The file's full path (for copying and for opening its folder). */
  path: string;
  /** Where it lives inside the folder, with `/` between folders. */
  relative: string;
  file: string;
  /** The folders between the library folder and the file (empty when it sits at the top). */
  dir: string;
  kind: FolderContentKind;
  applicationId?: string;
  titleId?: string;
  version?: number;
  /** The version the game shows ("1.0.4") when the package says it. */
  versionLabel?: string;
  /** The game's own name when something can name it. */
  name?: string;
  /** The name to show: the game's name, a stand-in built from its id, or (unrecognised) the file name. */
  label: string;
  /** An extra's own name when the optional online list knows it. */
  partName?: string;
  sizeBytes: number;
  fileSizeBytes: number;
  titlesInFile: number;
  compressed: boolean;
  damaged: boolean;
  reason?: FolderContentReason;
  /** The technical text behind the reason, for Details only. */
  problem?: string;
}

export interface FolderContentCounts {
  rows: number;
  files: number;
  games: number;
  updates: number;
  extras: number;
  unrecognised: number;
  damaged: number;
}

export interface FolderContents {
  folder: LibraryFolder;
  counts: FolderContentCounts;
  /** What the files add up to (each file once), whatever filter is on. */
  sizeBytes: number;
  /** Rows that match the filter and the search, and what their files add up to. */
  matched: number;
  matchedBytes: number;
  offset: number;
  limit: number;
  rows: FolderContentRow[];
}

export interface FolderContentsQuery {
  /** The folder's label. */
  folder: string;
  filter?: FolderContentFilter;
  query?: string;
  sort?: FolderContentSort;
  offset?: number;
  limit?: number;
}

export interface LibraryFolders {
  folders: LibraryFolder[];
  packages: number;
  lastScan: number | null;
}

/** What the person can change about a folder (the engine keeps the rest). */
export interface LibraryFolderEdit {
  label: string;
  path: string;
  purpose: FolderPurpose;
  enabled: boolean;
  priority: number;
}

export type LibraryTag = "damaged" | "no_base" | "missing_update" | "missing_extras" | "duplicate" | "new_to_card" | "update_ready" | "extras_ready" | "on_card" | "not_on_card" | "cant_add" | "complete";
export type LibraryFilterId = "complete" | "missing_update" | "missing_extras" | "damaged" | "duplicate" | "no_base" | "on_card" | "not_on_card" | "new_to_card" | "update_ready" | "extras_ready" | "ready" | "cant_add";
export type LibrarySort = "name" | "newest" | "size";
export type LibraryGroup = "none" | "letter" | "folder" | "status";

export interface LibraryVersion {
  version: number;
  /** An update's release number (`version >> 16`). */
  release?: number;
  /** The label the game shows ("1.0.4") when its own data belongs to this part. */
  display?: string;
}

/** How a card compares with one game (only when the list was asked with a card). */
export interface LibraryCardState {
  onCard: boolean;
  baseVersion?: number;
  updateVersion?: number;
  extras: number;
  newToCard: boolean;
  updateReady: boolean;
  extrasToAdd: number;
  /** The card has a newer update than the library holds. */
  libraryMissingUpdate: boolean;
  /** Extras on the card the library does not hold. */
  extrasOnlyOnCard: number;
  /** Why the library cannot add it: its files are damaged, or it has no game, only parts of one. */
  cantAdd?: "damaged" | "no_game";
  /** The parts "Add" brings by default (title ids) and how big that is. */
  addTitleIds: string[];
  addBytes: number;
}

/** One game of the library: a light row. */
export interface LibraryGame {
  /** The application id (16 hex digits). */
  id: string;
  /** Null when nothing could name the game (then `label` is a stand-in built from its id). */
  name?: string;
  nameSource: "control" | "online" | "title_id";
  label: string;
  publisher: string;
  /** The artwork file in the engine's icon cache; the view turns it into a picture with `libraryIcon`. */
  iconPath?: string;
  /** The picture itself, when the adapter already has it (the mock). */
  iconUrl?: string;
  base?: LibraryVersion;
  update?: LibraryVersion;
  extras: { have: number; known: number };
  sizeBytes: number;
  folders: string[];
  files: number;
  tags: LibraryTag[];
  /** The group the row sits in for the grouping asked for (a letter, a folder, a status). */
  group: string;
  card?: LibraryCardState;
}

export interface LibraryQuery {
  query: string;
  filters: LibraryFilterId[];
  folder?: string;
  sort: LibrarySort;
  group: LibraryGroup;
  /** Compare the games with this card. */
  cardId?: string;
}

export type LibraryCounts = Record<LibraryFilterId | "all", number>;

export interface LibraryList {
  total: number;
  matched: number;
  rows: LibraryGame[];
  /** Counts per filter over the games matching the search and the folder. */
  counts: LibraryCounts;
  groups: Array<{ key: string; count: number; start: number }>;
  folders: Array<{ label: string; games: number }>;
  packages: number;
  /** Packages waiting for their game name and artwork to be read (the next scan reads them). */
  namesPending: number;
  /** The card the rows were compared with. */
  card?: string;
}

export interface LibraryPart {
  titleId: string;
  kind: PartKind;
  /** Extras: the number shown ("Extra 3"). */
  number?: number;
  shortId: string;
  version: number;
  release?: number;
  sizeBytes: number;
  name?: string;
  nameSource?: NameSource;
  /** The name or a plain stand-in. */
  label: string;
  inLibrary: boolean;
  folder?: string;
  /** Only the file name; the folder is `folder`. */
  file?: string;
  compressed: boolean;
  damaged: boolean;
  onCard?: boolean;
  cardVersion?: number;
  /** Adding would bring it (the card lacks it or has an older one). */
  addable: boolean;
  selectedByDefault: boolean;
}

export interface LibraryFile {
  path: string;
  folder: string;
  file: string;
  sizeBytes: number;
  kinds: PartKind[];
  damaged: boolean;
  problem?: string;
  compressed: boolean;
}

export interface LibraryGameDetail {
  game: LibraryGame;
  base?: LibraryPart;
  update?: LibraryPart;
  extras: LibraryPart[];
  extrasSummary: { have: number; known: number; sizeBytes: number; named: number };
  files: LibraryFile[];
}

/** A game to add: with no `titleIds` the sensible default (what the card lacks or has older); otherwise exactly those parts. */
export interface LibrarySelectItem {
  applicationId: string;
  titleIds?: string[];
}

export interface LibrarySelection {
  /** Games that can be added with their parts and sizes. */
  games: Array<{ applicationId: string; label: string; parts: Array<{ titleId: string; kind: PartKind; version: number; sizeBytes: number }> }>;
  /** Games that cannot, with the plain reason code. */
  refused: Array<{ applicationId: string; label: string; code: "unknown_game" | "damaged" | "no_game" | "nothing_to_add" }>;
  sizeBytes: number;
  packageCount: number;
}

/** What a library scan reports when it ends. */
export interface LibraryScanSummary {
  packages: number;
  inspected: number;
  reused: number;
  failed: number;
  cancelled: boolean;
  elapsedMs: number;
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
  /** The installed permission helper is too old for this app (decided by its protocol, never by the build): it must be refreshed once with `setupCommand` before a write. */
  needsRefresh?: boolean;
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
  /** A partial result the screen can draw at once (the games read: what the console's list says, then each game's name, maker and picture). */
  data?: Record<string, unknown>;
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
  /** How many the check found, the engine's own count (never the length of a sample). */
  count: number;
  /** Empty folders: how many of them the safe clean-up removes (the memory card's are found and left alone). Less than `count` says so in one sentence. */
  removable?: number;
  /** Empty folders: how many more are on the memory card and have their own clean-up in Card health. */
  removableOnCard?: number;
  /** Present when the engine can tidy this up with one click (the same plan as the idea above). */
  fixId?: string;
}

export type AdviceKind = "big_unplayed" | "duplicate" | "balance" | "leftovers" | "folders";

export interface Advice {
  id: string;
  kind: AdviceKind;
  gameIds: string[];
  savesBytes: number;
  /** `folders` only: how many empty folders the clean-up removes, and how many folder markers it fixes (two different things, counted apart). */
  folders?: number;
  markers?: number;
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
  /** How many there are in all (the engine's own count; `details` is only a sample). */
  count?: number;
  /** How many of them the safe clean-up removes (empty folders: the console storage only). */
  fixCount?: number;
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
  /** Which fix this finding offers (the engine decides; a finding without one has no button). `archived_entries` carries `fixIds`. */
  fixKind?: FixKind;
  /** `archived_entries` only: the application ids of the leftover entries the fix removes. */
  fixIds?: string[];
}

/** The four fixes Card health can offer: empty folders on the console storage, empty folders on the memory card, the old signature patches, and the console's leftover entries for archived games. */
export type FixKind = "console_tidy" | "card_tidy" | "static_patches" | "archived_entries";

/** `not_checked`: nothing could be checked, which is neither good nor a problem. */
export type OverallHealth = "good" | "attention" | "problem" | "not_checked";

/** A check that could not run, in three plain parts. Never a problem. */
export interface UncheckedItem {
  id: string;
  code: string;
  title: string;
  whatHappened: string;
  stillSafe: string;
  whatToDo: string;
}

/** The one set of tidy-up numbers every screen shows (the engine's `tidy`). */
export interface TidyCounts {
  emptyFoldersFound: number;
  emptyFoldersRemovable: number;
  /** How many of the empty folders on the memory card the card clean-up removes (an older engine does not say: 0). */
  emptyFoldersRemovableOnCard: number;
  archiveMarkers: number;
}

export interface HealthReport {
  overall: OverallHealth;
  headline?: string;
  findings: HealthFinding[];
  tidy?: TidyCounts;
  /** What could not be checked, in plain words (one line each). */
  notChecked: string[];
  /** The same, each in three plain parts; listed apart from the findings. */
  unchecked?: UncheckedItem[];
}

/** "Check my games" (the engine's `GamesCheck`, docs/API_SURFACE.md): the full integrity check of the installed games. Read only. */
export type GameCheckStatus = "good" | "damaged" | "incomplete" | "unreadable" | "archived" | "not_checked";
export type GameCheckKind = "base" | "update" | "add_on" | "other";
export type GameCheckWhat = "does_not_match" | "missing" | "wrong_size" | "unreadable";

/** One file of a game that is not as it should be (the end of its id is shown quietly; nobody is asked to read an id). */
export interface GameCheckProblem {
  contentId: string;
  kind: GameCheckKind;
  what: GameCheckWhat;
  bytes: number | null;
}

export interface GameCheckGame {
  applicationId: string;
  name: string | null;
  version: string | null;
  status: GameCheckStatus;
  storage: StorageKind | "both";
  filesChecked: number;
  filesTotal: number;
  bytesChecked: number;
  problems: GameCheckProblem[];
  /** The three plain parts, in the engine's words (null for a game that is fine). */
  whatHappened: string | null;
  stillSafe: string | null;
  whatToDo: string | null;
}

export interface GamesCheckTotals {
  games: number;
  good: number;
  damaged: number;
  incomplete: number;
  unreadable: number;
  archived: number;
  notChecked: number;
  files: number;
  bytes: number;
}

export interface GamesCheck {
  card: string;
  /** When the check ended, as the engine wrote it (a date and time). */
  checkedAt: string;
  scope: "all" | "some";
  overall: "good" | "problem" | "not_checked";
  headline: string;
  games: GameCheckGame[];
  totals: GamesCheckTotals;
  /** What could not be looked at, three plain parts each (the same shape as Card health's). */
  unchecked: UncheckedItem[];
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
  | "helper_outdated"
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
  | "no_emummc"
  | "emummc_unusable"
  | "games_not_changeable"
  | "partly_updated"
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
  | "storage_stale"
  | "storage_failed"
  | "unknown";

export interface UiError {
  kind: ErrorKind;
  /** Raw text for the Details disclosure and the log. */
  detail?: string;
  /** Name of the thing involved (game, card). */
  subject?: string;
  /** The engine's own hint (for the permission step: the one-time setup command). */
  hint?: string;
  /** What was not changed, in the engine's own words (the care commands say it; it is the second of the three parts). */
  stillSafe?: string;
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
  /** Per-category facts: for the emuMMC the firmware, the games on console storage and the saves. */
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
