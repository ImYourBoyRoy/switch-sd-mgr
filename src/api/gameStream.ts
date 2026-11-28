// ./src/api/gameStream.ts
/**
 * The staged read of a card's games, folded into rows a screen can draw before the final list exists. The engine reports, in order: the
 * console's list (every installed game at once, with where it is stored: stage `read`), then one event per game as its Control data is read
 * (its name, maker, version label and picture: stage `metadata`), then, only when there are archived games, the long read of the console's name
 * cache (stage `remembered`). This module only folds those events (pure, tested); the final list from the engine always replaces the rows, and
 * a row that has been shown never goes back to a placeholder.
 */
import { t } from "../i18n";
import type { Game, JobProgress, StorageKind } from "./types";

export interface StreamRow {
  id: string;
  name: string | null;
  publisher: string;
  displayVersion: string;
  iconPath: string | null;
  storage: StorageKind | "both";
  /** Its name, maker and picture have been read (or could not be: the row is settled either way). */
  named: boolean;
}

export type StreamStage = "idle" | "list" | "names" | "remembered" | "done";

export interface GameStream {
  /** Installed games in the order the console lists them (no duplicates). */
  order: string[];
  rows: Record<string, StreamRow>;
  stage: StreamStage;
  /** The engine's own counts, absolute: games on the card, archived games. */
  games: number;
  archived: number;
  /** "n of m" of the current stage, when the engine says. */
  done: number | null;
  total: number | null;
}

export const EMPTY_STREAM: GameStream = { order: [], rows: {}, stage: "idle", games: 0, archived: 0, done: null, total: null };

const text = (value: unknown): string | null => (typeof value === "string" && value.trim() !== "" ? value : null);
const storageOf = (value: unknown): StorageKind | "both" => (value === "card" || value === "console" || value === "both" ? value : "console");

/** Folds one progress event into the stream. Events of other reads are ignored. */
export function foldGameEvent(previous: GameStream, event: JobProgress): GameStream {
  const stage: StreamStage | null = event.stage === "read" ? "list" : event.stage === "metadata" ? "names" : event.stage === "remembered" ? "remembered" : null;
  if (stage === null) return previous;
  const rows = { ...previous.rows };
  const order = [...previous.order];
  for (const item of event.discovered ?? []) {
    if (item.kind !== undefined && item.kind !== "game") continue;
    const data = item.data ?? {};
    const existing = rows[item.id];
    if (data.stage === "names") {
      const row: StreamRow = existing ?? { id: item.id, name: null, publisher: "", displayVersion: "", iconPath: null, storage: "console", named: false };
      rows[item.id] = { ...row, name: text(data.name) ?? row.name, publisher: text(data.publisher) ?? row.publisher, displayVersion: text(data.display_version) ?? row.displayVersion, iconPath: text(data.icon_path) ?? row.iconPath, named: true };
      if (!existing) order.push(item.id);
    } else if (!existing) {
      rows[item.id] = { id: item.id, name: null, publisher: "", displayVersion: "", iconPath: null, storage: storageOf(data.storage), named: false };
      order.push(item.id);
    }
  }
  const found = event.found ?? {};
  // A stage never goes backwards: once the names are coming, a late repeat of the list does not undo it.
  const rank: Record<StreamStage, number> = { idle: 0, list: 1, names: 2, remembered: 3, done: 4 };
  return {
    order,
    rows,
    stage: rank[stage] >= rank[previous.stage] ? stage : previous.stage,
    games: typeof found.games === "number" ? found.games : previous.games,
    archived: typeof found.archived === "number" ? found.archived : previous.archived,
    done: typeof event.done === "number" ? event.done : previous.done,
    total: typeof event.total === "number" && event.total > 0 ? event.total : previous.total,
  };
}

/** The stand-in for a game whose name is not read yet: its id, never "Unnamed". */
export function standInName(id: string): string {
  return t("games.standIn", { id: id.slice(-4).toUpperCase() });
}

/** The rows as games a screen can list: the stand-in name and no picture until the name arrives; `pending` says it is still being read. */
export function streamGames(stream: GameStream, iconOf: (path: string) => string | undefined): Game[] {
  return stream.order.map((id): Game => {
    const row = stream.rows[id];
    return {
      id,
      name: row.name ?? standInName(id),
      publisher: row.publisher,
      displayVersion: row.displayVersion,
      iconUrl: row.iconPath ? iconOf(row.iconPath) : undefined,
      sizeBytes: 0,
      storage: row.storage,
      parts: [],
      extraMissing: 0,
      problems: [],
      pending: !row.named,
      partial: true,
    };
  });
}

/**
 * Settles a streamed list against the final one: the final list is the truth, but a game that was already on screen keeps its place (the
 * list is only ever added to and refined while it loads). Returns the final games in the order they were first seen, then any that are new.
 */
export function settle(stream: GameStream, finalGames: Game[]): Game[] {
  const seen = new Map(stream.order.map((id, index) => [id, index]));
  const known = finalGames.filter((g) => seen.has(g.id)).sort((a, b) => (seen.get(a.id) ?? 0) - (seen.get(b.id) ?? 0));
  const rest = finalGames.filter((g) => !seen.has(g.id));
  return [...known, ...rest];
}
