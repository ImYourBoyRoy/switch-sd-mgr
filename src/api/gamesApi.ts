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
  CardInfo,
  FoundGame,
  Game,
  GameDetail,
  HelperStatus,
  JobProgress,
  LibrarySource,
  Plan,
  RunResult,
  SpaceReport,
  HealthFinding,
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

  librarySources(): Promise<LibrarySource[]>;
  saveLibrarySources(sources: LibrarySource[]): Promise<LibrarySource[]>;
  /** Looks through the sources and returns what could be added or updated for this card. */
  scanLibrary(cardId: string, onProgress?: ProgressListener): Promise<FoundGame[]>;

  planAdd(cardId: string, selection: AddSelection): Promise<Plan>;
  planUpdates(cardId: string): Promise<{ plan: Plan; offers: Array<{ gameId: string; what: string }> }>;
  planRemove(cardId: string, gameId: string, parts: "everything" | "extras" | "update"): Promise<Plan>;
  planMove(cardId: string, gameId: string, to: StorageKind): Promise<Plan>;

  /** Builds the change, applies it with the platform's permission step, and checks the result. */
  runPlan(cardId: string, planId: string, onProgress?: ProgressListener): Promise<RunResult>;
  cancel(): Promise<void>;

  spaceReport(cardId: string): Promise<SpaceReport>;
  cardHealth(cardId: string): Promise<HealthFinding[]>;
  runFix(cardId: string, fixId: string, onProgress?: ProgressListener): Promise<RunResult>;

  listUndo(cardId: string): Promise<UndoEntry[]>;
  undo(cardId: string, undoId: string, onProgress?: ProgressListener): Promise<RunResult>;

  helperStatus(): Promise<HelperStatus>;
  /** Pushes card plug/unplug and background progress; returns an unsubscribe. */
  subscribeCards(listener: (cards: CardInfo[]) => void): Unsubscribe;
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
  return shouldUseMock() ? createMockApi() : createRealApi();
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
