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
  LibrarySource,
  NamesStatus,
  Plan,
  RunResult,
  QueueEntry,
  QueueOutcome,
  RepairPlan,
  RemoveItem,
  RemoveOptions,
  SpaceCheck,
  SpaceReport,
  HealthReport,
  FirmwareInfo,
  FirmwarePlanSummary,
  UiError,
  UndoEntry,
  Unsubscribe,
  StorageKind,
} from "./types";
import { createMockApi } from "./mockApi";
import { createRealApi } from "./realApi";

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
  /** Ids of found games the user ticked. */
  foundIds: string[];
  storage: StorageKind;
}

export interface GamesApi {
  /** Connected cards. The main card is listed but never writable. */
  listCards(): Promise<CardInfo[]>;
  listGames(cardId: string): Promise<Game[]>;
  getGame(cardId: string, gameId: string): Promise<GameDetail>;
  /**
   * Where the names of extra content come from right now: the "Look up game and extra names online" setting and the state of the cached
   * public list (read-only, no network). The card stores no names for extras; the engine names them from the optional list and from the
   * library's file names, and the games' `parts` say which.
   */
  namesStatus(): Promise<NamesStatus>;
  /**
   * Looks again at the online title list when the setting is on (one conditional request for one public file, cached for days; nothing
   * about the card or the person is sent). Offline it quietly keeps what is on this computer. `changed` says names on screen may differ now.
   */
  refreshNames(force?: boolean): Promise<NamesStatus>;

  librarySources(): Promise<LibrarySource[]>;
  saveLibrarySources(sources: LibrarySource[]): Promise<LibrarySource[]>;
  /** Looks through the sources and returns what could be added or updated for this card. */
  scanLibrary(cardId: string, onProgress?: ProgressListener): Promise<FoundGame[]>;

  planAdd(cardId: string, selection: AddSelection): Promise<Plan>;
  /** The space check for a selection, before anything is planned in full (needs no confirmation). */
  checkSpace(cardId: string, selection: AddSelection): Promise<SpaceCheck>;
  /** `exclude`: found ids left out of the update (for example to make it fit). */
  planUpdates(cardId: string, exclude?: string[]): Promise<{ plan: Plan; offers: Array<{ gameId: string; what: string }> }>;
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
   * Clone to a new SD card: the read-only plan (categories with sizes, the three layouts, whether it fits, what to leave out). It writes
   * nothing to any card. The main card may be the source and is refused as a destination (an error of kind `clone_main_card`).
   */
  clonePlan(request: CloneRequest, onProgress?: ProgressListener): Promise<ClonePlan>;

  /** The system software on the card (read-only). */
  firmwareStatus(cardId: string): Promise<FirmwareInfo>;
  /** What installing a firmware folder would do (read-only; writing it to a card is not offered). */
  planFirmware(cardId: string, folder: string, hardware: "mariko" | "erista"): Promise<FirmwarePlanSummary>;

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

const GamesApiContext = createContext<GamesApi | null>(null);

/** Mock is used in tests, in the browser without Tauri, and with `?mock=1`. */
export function shouldUseMock(): boolean {
  if (typeof window === "undefined") return true;
  const search = window.location?.search ?? "";
  if (/[?&]mock=1\b/.test(search)) return true;
  if (/[?&]mock=0\b/.test(search)) return false;
  const tauri = (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
  return tauri === undefined;
}

export function createDefaultApi(): GamesApi {
  // In the browser preview the mock paces its scans so the loading scenes can be seen (tests build their own, unpaced mock).
  return shouldUseMock() ? createMockApi({ paced: true }) : createRealApi();
}

export function GamesApiProvider({ api, children }: { api?: GamesApi; children: ReactNode }) {
  const value = useMemo(() => api ?? createDefaultApi(), [api]);
  return createElement(GamesApiContext.Provider, { value }, children);
}

export function useGamesApi(): GamesApi {
  const api = useContext(GamesApiContext);
  if (!api) throw new Error("GamesApiProvider is missing");
  return api;
}
