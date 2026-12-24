// ./src/api/gamesApi.ts
/**
 * The one door between the screens and the engine. Screens depend only on `GamesApi`; a mock
 * implementation backs tests and `?mock=1` development, and a real one calls the Tauri commands
 * (see realApi.ts and docs/UX.md section "Engine contract"). Errors are thrown as `UiErrorException`
 * so every screen can render the same three-part message.
 */
import { createContext, createElement, useContext, useMemo } from "react";
import type { ReactNode } from "react";
import type {
  FolderContents,
  FolderContentsQuery,
  AppUpdateInfo,
  AppUpdateResult,
  CardInfo,
  ClonePlan,
  CloneRequest,
  FoundGame,
  Game,
  GameDetail,
  HelperStatus,
  JobProgress,
  LibraryFolderEdit,
  LibraryFolders,
  LibraryGameDetail,
  LibraryList,
  LibraryQuery,
  LibraryScanSummary,
  LibrarySelectItem,
  LibrarySelection,
  LibrarySource,
  NamesDb,
  NamesDbUpdate,
  EmummcGames,
  KeyFile,
  Plan,
  RunResult,
  QueueEntry,
  QueueOutcome,
  RepairPlan,
  RemoveItem,
  RemoveOptions,
  SpaceCheck,
  SpaceReport,
  CardGames,
  HealthReport,
  FirmwareInfo,
  FirmwarePlanSummary,
  GamesCheck,
  UiError,
  UndoEntry,
  Unsubscribe,
  StorageKind,
} from "./types";
import type { BootApplyView, BootChange, BootMenuStatus, BootPlan, BootUndoView } from "./bootTypes";
import type { OwnApplyView, OwnFilesView, OwnSaveView } from "./ownTypes";
import type { CareApplyView, CareCardsView, CareLeaveAloneRequest, CareLeaveAloneView, CarePlan, CarePlanRequest, CareRuns, CareStatusRequest, CareStatusView, CareUndoView, CareVerifyView, IconRequest, IconView } from "./careTypes";
import type { BackupReason, EmummcBackup, EmummcBackupPlan, EmummcBackupRecord, EmummcBackupVerify, EmummcBackups, EmummcRestore, RestoreConfirmation } from "./backupTypes";
import type { StoragePlan, StorageOutcome, StorageRequest, StorageSettings, StorageSettingsChange, StorageStatus } from "./storageTypes";
import { createRealApi } from "./realApi";
import { withDataCache } from "./cachedApi";
import type { CachedApi } from "./cachedApi";
import type { DataStore } from "./dataStore";

export class UiErrorException extends Error {
  readonly error: UiError;
  constructor(error: UiError) {
    super(error.detail ?? error.kind);
    this.name = "UiErrorException";
    this.error = error;
  }
}

export function toUiError(value: unknown): UiError {
  if (value instanceof UiErrorException) return value.error;
  const text = value instanceof Error ? value.message : typeof value === "string" ? value : JSON.stringify(value);
  return { kind: "unknown", detail: text };
}

export type ProgressListener = (progress: JobProgress) => void;

export interface AddSelection {
  /** Ids of found games the user ticked, or selection keys of library games (`selectionKey`, remembered by `librarySelect`). */
  foundIds: string[];
  storage: StorageKind;
}

export interface GamesApi {
  /** Connected cards. The main card is listed but never writable. */
  listCards(): Promise<CardInfo[]>;
  /**
   * Everything on the card. With `onProgress` the read reports itself in stages as it goes (stage `read`: the console's list, every game at once
   * with where it is stored; `metadata`: one event per game with its name, maker, version label and picture; `remembered`: the long read of
   * the console's name cache for archived games), so a screen can draw rows before the final list arrives (`src/api/gameStream.ts`).
   */
  listGames(cardId: string, onProgress?: ProgressListener): Promise<Game[]>;
  /**
   * Optional. Puts what the last look for updates found (a game's offered update, its missing extras) onto a list of games read earlier, so a list kept by the data store
   * never shows an old offer. An engine that carries that on the list itself leaves it out.
   */
  overlayGames?(cardId: string, games: Game[]): Game[];
  getGame(cardId: string, gameId: string): Promise<GameDetail>;
  /** Where this card's games live and what the app may do with them (the engine's `facts.games`); the screens offer a change only when `canChange`. */
  cardGames(cardId: string): Promise<CardGames>;
  /**
   * The Game names database on this computer: what it holds, when it changed, and its two switches (the engine's `names_db_status`; asks nobody).
   * The card's own names always win; the list names the games and extras the card could not.
   */
  namesDbStatus(): Promise<NamesDb>;
  /**
   * Looks at the list. `auto` is the app's own look when it starts: it asks nobody unless "Keep it up to date" is on and a look is due. Without it the
   * look is now (one conditional request: a few hundred bytes when nothing changed, the whole list once when it did). Offline it keeps what is on this
   * computer and says so. `changed` says names on screen may differ now.
   */
  namesDbUpdate(options?: { auto?: boolean }): Promise<NamesDbUpdate>;
  /** Changes the switches that are given and returns the status afterwards. */
  namesDbSettings(change: { keepUpToDate?: boolean; fetchPictures?: boolean }): Promise<NamesDb>;
  /**
   * Fetches the pictures the list has for these games (ones the card has no picture for); refused unless "Also fetch pictures" is on. Returns how many
   * were fetched, so the screen reads the games again when it is more than none.
   */
  namesDbPictures(titleIds: string[]): Promise<number>;
  /** What the app keeps on this computer with its sizes and the retention settings (the engine's `storage_status`). Reads only. */
  storageStatus(): Promise<StorageStatus>;
  /** What freeing one item would remove: every path with its size and why, what stays, and the `planHash` the free step needs. Reads only. */
  storagePlan(request: StorageRequest): Promise<StoragePlan>;
  /** Removes exactly the planned list once `confirm` is its `planHash`; only the app's own cache and saved-copy folders, never a card, a key or a backup. */
  storageFree(request: StorageRequest, confirm: string): Promise<StorageOutcome>;
  /** Changes the retention settings that are given and returns them all. */
  storageSettings(change: StorageSettingsChange): Promise<StorageSettings>;
  /** The games the card's emuMMC keeps in its own storage, read only (applicable only for a card whose own games are in the console's own storage). */
  emummcGames(cardId: string): Promise<EmummcGames>;
  /** The key file this card is read with: where it came from and the console it belongs to (never a key). */
  keyFile(cardId?: string): Promise<KeyFile>;

  librarySources(): Promise<LibrarySource[]>;
  saveLibrarySources(sources: LibrarySource[]): Promise<LibrarySource[]>;
  /**
   * Looks through the sources and returns what could be added or updated for this card. `options.installs: false` plans only for the games
   * already on the card (updates and extra content), which is much faster.
   */
  scanLibrary(cardId: string, onProgress?: ProgressListener, options?: { installs?: boolean }): Promise<FoundGame[]>;

  /** The library's folders with state in words and the counts the saved index holds (right before any scan has run in this session). */
  libraryFolders(): Promise<LibraryFolders>;
  /** Replaces the folder list (adding, pausing, removing; the person's files are never touched). Returns the folders as they now stand. */
  saveLibraryFolders(folders: LibraryFolderEdit[]): Promise<LibraryFolders>;
  /**
   * Looks through the games folders and fills the saved index. Streams `onProgress` events with running `found` counts (games, updates,
   * extras, damaged) and the things `discovered` along the way. `cancel()` stops it safely; a stopped scan resumes.
   */
  scanLibraryFolders(options?: { rescan?: boolean; /** Look through only the folder with this label; the others keep what the saved index holds. */ folder?: string }, onProgress?: ProgressListener): Promise<LibraryScanSummary>;
  /**
   * Optional (the folder manager): what is inside one games folder, from the saved index alone (no scan, no hashing), filtered, searched, sorted and paged by the engine.
   * An engine without it leaves the Contents window out.
   */
  libraryFolderContents?(query: FolderContentsQuery): Promise<FolderContents>;
  /** Optional (the folder manager): opens the folder with this label in the computer's file manager. The engine finds the folder by its label; a path is never sent. */
  libraryFolderOpen?(label: string): Promise<void>;
  /** Optional (the folder manager): gives the folder a new name in the app (the list, the saved index and its mark follow; the folder on the computer is not touched). Returns the label now in use. */
  libraryFolderRename?(label: string, newLabel: string): Promise<string>;
  /** One light row per game, searched, filtered, sorted and grouped by the engine; with `cardId` each row says how that card compares. */
  libraryList(query: LibraryQuery): Promise<LibraryList>;
  /** One game part by part (the game, its update, every extra) and every file with its folder. */
  libraryGame(applicationId: string, cardId?: string): Promise<LibraryGameDetail>;
  /**
   * Resolves "add these games or parts" into what will be installed (sizes, refusals) and remembers it under `selectionKey(item)` so
   * `checkSpace` and `planAdd` take those keys as `foundIds`. With a card the default parts are what the card lacks or has older.
   */
  librarySelect(cardId: string | undefined, items: LibrarySelectItem[]): Promise<LibrarySelection>;
  /** The picture for a game's artwork file (from the engine's icon cache), or undefined when there is none. */
  libraryIcon(iconPath: string): Promise<string | undefined>;

  planAdd(cardId: string, selection: AddSelection): Promise<Plan>;
  /** The space check for a selection, before anything is planned in full (needs no confirmation). */
  checkSpace(cardId: string, selection: AddSelection): Promise<SpaceCheck>;
  /**
   * `exclude`: found ids left out of the update (for example to make it fit). `options.extras: false` leaves extra content out;
   * `options.skipOverBytes` leaves anything bigger out and says how many in `skippedBig`.
   * Updates the card has no room for are left out of the plan too, and counted in `skippedNoSpace` with the bytes they would need,
   * so the screen can say so instead of letting them vanish. `options.only` plans just those games (application ids): the Update button in one game's
   * panel updates that game, never every game on the card.
   */
  planUpdates(cardId: string, exclude?: string[], options?: { extras?: boolean; skipOverBytes?: number | null; only?: string[] }): Promise<{ plan: Plan; offers: Array<{ gameId: string; what: string }>; skippedBig?: number; skippedNoSpace?: { count: number; bytes: number } }>;
  planRemove(cardId: string, gameId: string, parts: "everything" | "extras" | "update"): Promise<Plan>;
  /** One plan, one confirmation, one change for many games; optionally saves an NSP copy of each first. Removing is final. */
  planRemoveMany(cardId: string, items: RemoveItem[], options: RemoveOptions): Promise<Plan>;
  planMove(cardId: string, gameId: string, to: StorageKind): Promise<Plan>;
  /** For a game whose move was left half done: the two ways out, each with its own review (read-only). Run one with `runPlan`. */
  planMoveRepair(cardId: string, gameId: string): Promise<RepairPlan>;

  /** Builds the change, applies it with the platform's permission step, and checks the result. */
  runPlan(cardId: string, planId: string, onProgress?: ProgressListener): Promise<RunResult>;
  cancel(): Promise<void>;

  spaceReport(cardId: string): Promise<SpaceReport>;
  /** Read-only check of a card: three plain sentences per finding. */
  cardHealth(cardId: string): Promise<HealthReport>;
  /** What the safe clean-ups would do (read-only); run it with runPlan, then undo it like any change. */
  planFix(cardId: string): Promise<Plan>;
  /**
   * "Check my games": reads every file of the installed games and compares it with what it should be (the engine's `cmd_games_check`). READ ONLY and slow (about a minute
   * for every 5 GB). `only` limits it to those games (application ids). Streams stage `check` with `done` and `total` in BYTES and `found.games_done` / `found.games_total`;
   * `cancel()` stops it and the call rejects with the `cancelled` error. Never cached: it is the person's own action.
   */
  checkGames(cardId: string, only?: string[], onProgress?: ProgressListener): Promise<GamesCheck>;

  /**
   * Clone to a new SD card: the read-only plan (categories with sizes, the three layouts, whether it fits, what to leave out). It writes
   * nothing to any card. The main card may be the source and is refused as a destination (an error of kind `clone_main_card`).
   */
  clonePlan(request: CloneRequest, onProgress?: ProgressListener): Promise<ClonePlan>;

  /** The firmware on the card (read-only). */
  firmwareStatus(cardId: string): Promise<FirmwareInfo>;
  /** What installing a firmware folder would do (read-only; writing it to a card is not offered). */
  planFirmware(cardId: string, folder: string, hardware: "mariko" | "erista"): Promise<FirmwarePlanSummary>;

  /** Every attached card, classified by what is ON it (Switch card, empty card, card to format, ...). Read-only and quick. */
  careCards(): Promise<CareCardsView>;
  /**
   * What is on one card and what is out of date: the start-up files, the firmware verdict, every app (installed, not installed, out
   * of date) and plain findings. Read-only. Streams progress (`cards`, `online` and `card` stages with counts and what was checked). The
   * network is used only with `refresh` ("Look again"); `deep` also reads the console software inside the card's emuMMC (needs the keys).
   */
  careStatus(request: CareStatusRequest, onProgress?: ProgressListener): Promise<CareStatusView>;
  /** One app icon: the picture inside the app's own file on a card, or the catalogue's picture. `found: false` is normal (a letter is shown). */
  iconGet(request: IconRequest): Promise<IconView>;

  /**
   * "Make this card current", step one (read-only): the exact steps, sizes, where each download comes from, the Home Menu themes that are switched
   * off first, what could not be planned and why, the space check and the `plan_hash`. Nothing is written to any card. Refuses the main card.
   */
  carePlan(request: CarePlanRequest, onProgress?: ProgressListener): Promise<CarePlan>;
  /**
   * Steps two and three of one confirmed plan: prepares its files on this computer (downloads proven, unpacked) and puts them on the card through
   * the journal, then checks the card. Streams staged progress (`step-0..2` with the engine's own counts). Only for a card that may be written.
   */
  careMakeCurrent(card: string, planHash: string, onProgress?: ProgressListener): Promise<CareApplyView>;
  /**
   * "Leave this one alone" for one thing on a card (Atmosphere, Hekate, the firmware or an app), remembered in the card's own record: it is no longer
   * counted as behind and no plan includes it until `stop`. Writes only that one small file, through the journaled writer, with Undo. Never the main card.
   */
  careLeaveAlone(request: CareLeaveAloneRequest, onProgress?: ProgressListener): Promise<CareLeaveAloneView>;
  /** Puts a finished or half-finished run back exactly (refuses, naming the files, when the card changed since). */
  careUndo(card: string, runId: string, onProgress?: ProgressListener): Promise<CareUndoView>;
  /** The card's runs on this computer and any run still journaled on the card. Read-only. */
  careRuns(card: string): Promise<CareRuns>;
  /** Re-reads the card and compares it with a run (read-only). */
  careVerify(card: string, runId?: string): Promise<CareVerifyView>;

  /**
   * The backups repository for a card (read-only; the app lists them, a person never types a path): every backup with its record, whether it was
   * read back and matched, and which are of THIS card's emuMMC (`guard`), plus whether the repository holds a checked backup of it (`for_card`).
   */
  emummcBackups(card: string): Promise<EmummcBackups>;
  /** What a backup of the card's emuMMC would be (read-only): kind, size, where it goes, free space with the 15 GiB reserve, how long it may take. */
  emummcBackupPlan(card: string, reason?: BackupReason): Promise<EmummcBackupPlan>;
  /**
   * Makes the backup (the card is only read; the file is written on this computer): copied, hashed, renamed, recorded and read back. `planHash` is the
   * plan's hash. Streams the bytes copied and then the bytes checked. `cancel()` stops it and deletes what was made.
   */
  emummcBackup(card: string, planHash: string, reason: BackupReason, onProgress?: ProgressListener): Promise<EmummcBackup>;
  /** Reads a backup again and compares it with its record; writes only the record's check date. */
  emummcBackupVerify(image: string, onProgress?: ProgressListener): Promise<EmummcBackupVerify>;
  /** Makes the record of a backup that has none (hashes it, reads its firmware when the keys allow). */
  emummcBackupRecord(image: string, onProgress?: ProgressListener): Promise<EmummcBackupRecord>;
  /**
   * "Put my emuMMC back from a backup", step one (read-only, minutes): compares the card's emuMMC partition with the image in full and says how many
   * areas differ, how much would be written, what the image's checksum file said and who the backup came from (`guard`). Streams the bytes compared.
   * `cancel()` stops it safely. A card with no emuMMC, another size or another kind is refused in three parts.
   */
  emummcRestorePlan(card: string, image: string, onProgress?: ProgressListener): Promise<EmummcRestore>;
  /**
   * Step two: the plan is made again (the card must be what was shown), only the differing areas are written through the card writer with a safety
   * copy saved first, then read back and compared with the image. `planHash` is the plan's hash; `confirmation` (the card's name typed and the tick) is
   * needed when the plan's `guard.strong_confirmation` is true. It cannot be stopped once the writing starts.
   */
  emummcRestoreApply(card: string, image: string, planHash: string, confirmation?: RestoreConfirmation, onProgress?: ProgressListener): Promise<EmummcRestore>;

  /** The card's boot menu (Hekate's entries) in plain words, read-only. A card with no Hekate is a calm `state`, not an error. */
  bootMenuStatus(card: string): Promise<BootMenuStatus>;
  /** Plans ONE change to the boot menu (read-only): the sentence, what changes and what stays, warnings, refusals and the `plan_hash`. */
  bootMenuPlan(card: string, change: BootChange): Promise<BootPlan>;
  /** Writes the planned menu file through the journaled writer and reads it back. `planHash` is the plan's hash. Never the main card. */
  bootMenuApply(card: string, planHash: string, onProgress?: ProgressListener): Promise<BootApplyView>;
  /** Puts a boot menu change back exactly (the run id is the apply's `undo_id`). */
  bootMenuUndo(card: string, runId: string, onProgress?: ProgressListener): Promise<BootUndoView>;

  /** Your own files (themes, scripts, boot pictures) in the folder you keep, set against the card: what is there, what is missing, what differs. Read-only. */
  ownFilesStatus(card: string): Promise<OwnFilesView>;
  /** Plans putting your files on the card (read-only): the sentence, counts, the files, what is left out and the `plan_hash`. `replaceDifferent` also puts the ones the card has with other bytes, each saved first. */
  ownFilesPlan(card: string, replaceDifferent?: boolean): Promise<OwnFilesView>;
  /** Puts the planned files on the card through the journaled writer and reads them back. `planHash` is the plan's hash. Never the main card without the owner's say-so. */
  ownFilesApply(card: string, planHash: string, onProgress?: ProgressListener): Promise<OwnApplyView>;
  /** Takes the files back off the card exactly as they were (the run id is the apply's `undo_id`). */
  ownFilesUndo(card: string, runId: string, onProgress?: ProgressListener): Promise<CareUndoView>;
  /** What of yours is on the card and not yet in your folder (read-only). Nothing on the card changes. */
  ownFilesSavePlan(card: string): Promise<OwnSaveView>;
  /** Copies those files from the card into your folder; never replaces a file already there. `planHash` is the save plan's hash. */
  ownFilesSave(card: string, planHash: string): Promise<OwnSaveView>;

  /** The waiting list (work queued from the command line or elsewhere). */
  listQueue(): Promise<QueueEntry[]>;
  /** Runs the whole list and applies it; running again after a stop retries only what is left. */
  runQueue(onProgress?: ProgressListener): Promise<QueueOutcome>;
  clearQueue(): Promise<number>;

  listUndo(cardId: string): Promise<UndoEntry[]>;
  undo(cardId: string, undoId: string, onProgress?: ProgressListener): Promise<RunResult>;

  helperStatus(): Promise<HelperStatus>;

  /** This copy's own version (empty when the platform cannot tell). */
  appVersion(): Promise<string>;
  /** Looks for a newer version of the app (reads release information only; nothing is downloaded). `state: "unavailable"` when this build has no such command. */
  checkAppUpdate(): Promise<AppUpdateInfo>;
  /** Installs the newer version. `latest` must be the version the person was shown. Never called without a click. */
  applyAppUpdate(latest: string, onProgress?: ProgressListener): Promise<AppUpdateResult>;
  /** The quiet "Update available" notice: the start-up check found a newer version. Returns an unsubscribe. */
  subscribeAppUpdate(listener: (info: AppUpdateInfo) => void): Unsubscribe;
  /** Pushes card plug/unplug and background progress; returns an unsubscribe. */
  subscribeCards(listener: (cards: CardInfo[]) => void): Unsubscribe;
  /** Progress and discoveries of reads that have no callback of their own (a card scan, the health check); optional, so loaders run without it. */
  subscribeProgress?(listener: ProgressListener): Unsubscribe;
}

const GamesApiContext = createContext<CachedApi | null>(null);

/** Mock is used in tests, in the browser without Tauri, and with `?mock=1`. */
export function shouldUseMock(): boolean {
  if (typeof window === "undefined") return true;
  const search = window.location?.search ?? "";
  if (/[?&]mock=1\b/.test(search)) return true;
  if (/[?&]mock=0\b/.test(search)) return false;
  const tauri = (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
  return tauri === undefined;
}

/** The real engine, for an installed app. The browser preview and the tests choose their own (see main.tsx and `previewApi.ts`), so this file never pulls the mock engine in. */
export function createDefaultApi(): GamesApi {
  return createRealApi();
}

/**
 * Every screen reads through one shared store (`cachedApi.ts`): the same read is not asked of the engine twice until something that affects it changed or the person asks
 * again. `cache: false` hands the screens the bare engine (the few tests that want raw engine behaviour).
 */
export function GamesApiProvider({ api, children, cache = true }: { api?: GamesApi; children: ReactNode; cache?: boolean }) {
  const value = useMemo(() => {
    const base = api ?? createDefaultApi();
    return cache ? withDataCache(base) : passThrough(base);
  }, [api, cache]);
  return createElement(GamesApiContext.Provider, { value }, children);
}

/** The bare engine with the same extra members as the cached one, doing nothing (nothing is kept: every read goes to the engine). */
function passThrough(api: GamesApi): CachedApi {
  return Object.assign({ ...api }, { store: null as unknown as DataStore, peek: () => undefined, fresh: <T,>(read: () => Promise<T>) => read() });
}

export function useGamesApi(): GamesApi {
  const api = useContext(GamesApiContext);
  if (!api) throw new Error("GamesApiProvider is missing");
  return api;
}

/** The shared store behind the screens' reads (null when the screens read the bare engine). */
export function useDataStore(): DataStore | null {
  const api = useContext(GamesApiContext);
  if (!api) throw new Error("GamesApiProvider is missing");
  return api.store;
}

/**
 * `peek(() => api.x(id))`: what the shared store already holds for that one read, or undefined (nothing is started), so a screen can draw at once; `fresh(() => api.x(id))`:
 * the same read with the stored answer skipped (the person pressed Look again or Check again). Both are for a screen's one-call loaders.
 */
export function useReadControls(): { peek: CachedApi["peek"]; fresh: CachedApi["fresh"] } {
  const api = useContext(GamesApiContext);
  if (!api) throw new Error("GamesApiProvider is missing");
  return { peek: api.peek, fresh: api.fresh };
}
