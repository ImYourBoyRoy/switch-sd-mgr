// ./src/api/realApi.ts
/**
 * Engine adapter that calls the Tauri commands of the Rust layer (src-tauri/src/commands/games.rs,
 * built on core::api). It only translates: Rust shapes in, UI shapes out; Rust errors in, `UiError` out.
 *
 * Commands this adapter expects (names and payloads; adjust here when games.rs differs, nothing else changes):
 *   cmd_games_list_cards()                                   -> RustCard[]            (core::cards::Card)
 *   cmd_games_installed({ card })                            -> RustInstalled         (core::api::InstalledView + titleinfo fields)
 *   cmd_games_detail({ card, game })                         -> RustDetail            (core::api::TitleDetail)
 *   cmd_games_library_sources() / cmd_games_save_library_sources({ sources })
 *   cmd_games_library_scan({ card })                         -> RustFound[]           (core::library actions)
 *   cmd_games_plan({ card, kind, args })                     -> RustPlan              (core::api::*PlanView with a plan id)
 *   cmd_games_run({ card, plan })                            -> { undo_id?, summary }  (build delta + helper apply + verify)
 *   cmd_games_cancel()
 *   cmd_games_space({ card }) / cmd_games_health({ card }) / cmd_games_fix({ card, fix })
 *   cmd_games_undo_list({ card }) / cmd_games_undo({ card, undo })
 *   cmd_games_helper_status()                                -> core::api::HelperStatus
 * Progress arrives as the Tauri event `games-progress` with core::api::ProgressEvent payloads.
 * Rust errors arrive as core::api::ApiError { code, message, hint }.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AddSelection, GamesApi, ProgressListener } from "./gamesApi";
import { UiErrorException } from "./gamesApi";
import type {
  CardInfo,
  CardRole,
  ErrorKind,
  FoundGame,
  Game,
  GameDetail,
  GamePart,
  HealthFinding,
  JobProgress,
  LibrarySource,
  Plan,
  RunResult,
  SpaceReport,
  StorageKind,
  UiError,
  UndoEntry,
} from "./types";

interface RustApiError {
  code?: string;
  message?: string;
  hint?: string | null;
}

export function mapRustError(raw: unknown): UiError {
  const error = (typeof raw === "object" && raw !== null ? raw : { message: String(raw) }) as RustApiError;
  const message = error.message ?? String(raw);
  const lower = message.toLowerCase();
  const detail = error.hint ? `${message} (${error.hint})` : message;
  const table: Record<string, ErrorKind> = {
    busy: "busy",
    cancelled: "cancelled",
    helper_missing: "helper_missing",
    unsupported: "unsupported",
  };
  let kind: ErrorKind = table[error.code ?? ""] ?? "unknown";
  if (kind === "unknown") {
    if (error.code === "refused" || lower.includes("main card")) kind = lower.includes("space") ? "no_space" : "protected";
    else if (lower.includes("no such device") || lower.includes("not found") || lower.includes("input/output error")) kind = "card_removed";
    else if (lower.includes("not enough") || lower.includes("no space")) kind = "no_space";
    else if (lower.includes("damaged") || lower.includes("truncated")) kind = "damaged";
    else if (lower.includes("firmware") && lower.includes("needs")) kind = "needs_newer_system";
    else if (lower.includes("personalized")) kind = "personal_ticket";
  }
  return { kind, detail };
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (raw) {
    throw new UiErrorException(mapRustError(raw));
  }
}

async function withProgress<T>(onProgress: ProgressListener | undefined, run: () => Promise<T>): Promise<T> {
  if (!onProgress) return run();
  const stop = await listen<{ stage: string; message: string; done?: number | null; total?: number | null }>("games-progress", (event) => {
    onProgress({ stage: event.payload.stage, message: event.payload.message, done: event.payload.done ?? undefined, total: event.payload.total ?? undefined } satisfies JobProgress);
  });
  try {
    return await run();
  } finally {
    stop();
  }
}

interface RustCard {
  device: string;
  size_bytes: number;
  model?: string | null;
  role: string;
  free_bytes?: number;
  partitions?: Array<{ label?: string | null }>;
  firmware?: string;
}

export function mapCard(card: RustCard): CardInfo {
  const roles: Record<string, CardRole> = { main_card: "memory_card", test_card: "test_card", rcm_loader: "rcm_loader", switch_card: "memory_card" };
  const role = roles[card.role] ?? "other";
  const label = card.partitions?.find((p) => p.label)?.label ?? card.model ?? card.device;
  const isMain = card.role === "main_card";
  return {
    id: card.device,
    label,
    role,
    sizeBytes: card.size_bytes,
    freeBytes: card.free_bytes ?? 0,
    health: "unknown",
    writable: !isMain && role !== "rcm_loader" && role !== "other",
    reason: isMain ? "main" : role === "rcm_loader" ? "rcm" : undefined,
    firmware: card.firmware,
  };
}

interface RustPart {
  title_id: string;
  version: number;
  kind: string;
  storage: string;
  contents?: Array<{ size: number }>;
}
interface RustApp {
  application_id: string;
  records: RustPart[];
}
interface RustInstalled {
  inventory: { apps: RustApp[] };
  meta?: Record<string, { name?: string | null; publisher?: string | null; display_version?: string | null; icon_path?: string | null }>;
}

export function mapInstalled(view: RustInstalled, iconUrl: (path: string) => string = (p) => p): Game[] {
  return view.inventory.apps.map((app) => {
    const meta = view.meta?.[app.application_id] ?? {};
    const parts: GamePart[] = app.records.map((r) => ({
      titleId: r.title_id,
      kind: r.kind === "patch" ? "update" : r.kind === "add-on" ? "extra" : "base",
      version: r.version,
      storage: (r.storage.includes("sd") ? "card" : "console") as StorageKind,
      sizeBytes: (r.contents ?? []).reduce((s, c) => s + c.size, 0),
    }));
    const storages = new Set(parts.map((p) => p.storage));
    return {
      id: app.application_id,
      name: meta.name ?? "Unnamed game",
      publisher: meta.publisher ?? "",
      displayVersion: meta.display_version ?? "",
      iconUrl: meta.icon_path ? iconUrl(meta.icon_path) : undefined,
      sizeBytes: parts.reduce((s, p) => s + p.sizeBytes, 0),
      storage: storages.size > 1 ? "both" : (storages.values().next().value ?? "console"),
      parts,
      extraMissing: 0,
      problems: [],
    } satisfies Game;
  });
}

export function createRealApi(): GamesApi {
  return {
    listCards: async () => (await call<RustCard[]>("cmd_games_list_cards")).map(mapCard),
    listGames: async (card) => mapInstalled(await call<RustInstalled>("cmd_games_installed", { card })),
    getGame: (card, game) => call<GameDetail>("cmd_games_detail", { card, game }),
    librarySources: () => call<LibrarySource[]>("cmd_games_library_sources"),
    saveLibrarySources: (sources) => call<LibrarySource[]>("cmd_games_save_library_sources", { sources }),
    scanLibrary: (card, onProgress) => withProgress(onProgress, () => call<FoundGame[]>("cmd_games_library_scan", { card })),
    planAdd: (card, selection: AddSelection) => call<Plan>("cmd_games_plan", { card, kind: "add", args: selection }),
    planUpdates: (card) => call("cmd_games_plan", { card, kind: "update", args: {} }),
    planRemove: (card, game, parts) => call<Plan>("cmd_games_plan", { card, kind: "remove", args: { game, parts } }),
    planMove: (card, game, to) => call<Plan>("cmd_games_plan", { card, kind: "move", args: { game, to } }),
    runPlan: (card, plan, onProgress) => withProgress(onProgress, () => call<RunResult>("cmd_games_run", { card, plan })),
    cancel: () => call<void>("cmd_games_cancel"),
    spaceReport: (card) => call<SpaceReport>("cmd_games_space", { card }),
    cardHealth: (card) => call<HealthFinding[]>("cmd_games_health", { card }),
    runFix: (card, fix, onProgress) => withProgress(onProgress, () => call<RunResult>("cmd_games_fix", { card, fix })),
    listUndo: (card) => call<UndoEntry[]>("cmd_games_undo_list", { card }),
    undo: (card, undo, onProgress) => withProgress(onProgress, () => call<RunResult>("cmd_games_undo", { card, undo })),
    helperStatus: () => call("cmd_games_helper_status"),
    subscribeCards(listener) {
      let stop: (() => void) | undefined;
      let closed = false;
      void listen<RustCard[]>("games-cards-changed", (event) => listener(event.payload.map(mapCard))).then((fn) => {
        if (closed) fn();
        else stop = fn;
      });
      return () => {
        closed = true;
        stop?.();
      };
    },
  };
}
