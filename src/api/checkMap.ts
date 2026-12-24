// ./src/api/checkMap.ts
/**
 * "Check my games": the engine's `GamesCheck` (snake_case, docs/API_SURFACE.md `cmd_games_check`) as the screens use it, and the progress event of the check
 * as the shared job panel reads it. Pure functions, no engine calls.
 */
import type { GameCheckGame, GameCheckKind, GameCheckProblem, GameCheckStatus, GameCheckWhat, GamesCheck, JobProgress } from "./types";

export interface RustCheckProblem {
  content_id: string;
  kind: string;
  what: string;
  bytes?: number | null;
}

export interface RustCheckGame {
  application_id: string;
  name?: string | null;
  version?: string | null;
  status: string;
  storage?: string;
  files_checked?: number;
  files_total?: number;
  bytes_checked?: number;
  problems?: RustCheckProblem[];
  what_happened?: string | null;
  still_safe?: string | null;
  what_to_do?: string | null;
}

export interface RustGamesCheck {
  card: string;
  checked_at: string;
  scope?: string;
  overall: string;
  headline?: string;
  games?: RustCheckGame[];
  totals?: Partial<Record<"games" | "good" | "damaged" | "incomplete" | "unreadable" | "archived" | "not_checked" | "files" | "bytes", number>>;
  unchecked?: Array<{ code: string; title: string; what_happened: string; still_safe: string; what_to_do: string }>;
}

const STATUSES: ReadonlySet<string> = new Set<GameCheckStatus>(["good", "damaged", "incomplete", "unreadable", "archived", "not_checked"]);
const KINDS: ReadonlySet<string> = new Set<GameCheckKind>(["base", "update", "add_on", "other"]);
const WHATS: ReadonlySet<string> = new Set<GameCheckWhat>(["does_not_match", "missing", "wrong_size", "unreadable"]);

/** A word the engine sent that this app does not know is treated as the careful reading (`not_checked`, `other`, `unreadable`): never as good. */
const statusOf = (raw: string): GameCheckStatus => (STATUSES.has(raw) ? (raw as GameCheckStatus) : "not_checked");

function mapProblem(p: RustCheckProblem): GameCheckProblem {
  return { contentId: p.content_id, kind: KINDS.has(p.kind) ? (p.kind as GameCheckKind) : "other", what: WHATS.has(p.what) ? (p.what as GameCheckWhat) : "unreadable", bytes: p.bytes ?? null };
}

function mapGame(g: RustCheckGame): GameCheckGame {
  return {
    applicationId: g.application_id,
    name: g.name ?? null,
    version: g.version ?? null,
    status: statusOf(g.status),
    storage: g.storage === "console storage" ? "console" : g.storage === "both" ? "both" : "card",
    filesChecked: g.files_checked ?? 0,
    filesTotal: g.files_total ?? 0,
    bytesChecked: g.bytes_checked ?? 0,
    problems: (g.problems ?? []).map(mapProblem),
    whatHappened: g.what_happened ?? null,
    stillSafe: g.still_safe ?? null,
    whatToDo: g.what_to_do ?? null,
  };
}

export function mapGamesCheck(raw: RustGamesCheck): GamesCheck {
  const totals = raw.totals ?? {};
  const games = (raw.games ?? []).map(mapGame);
  return {
    card: raw.card,
    checkedAt: raw.checked_at,
    scope: raw.scope === "some" ? "some" : "all",
    overall: raw.overall === "good" ? "good" : raw.overall === "problem" ? "problem" : "not_checked",
    headline: raw.headline ?? "",
    games,
    totals: {
      games: totals.games ?? games.length,
      good: totals.good ?? 0,
      damaged: totals.damaged ?? 0,
      incomplete: totals.incomplete ?? 0,
      unreadable: totals.unreadable ?? 0,
      archived: totals.archived ?? 0,
      notChecked: totals.not_checked ?? 0,
      files: totals.files ?? 0,
      bytes: totals.bytes ?? 0,
    },
    unchecked: (raw.unchecked ?? []).map((u, i) => ({ id: `${u.code}:${i}`, code: u.code, title: u.title, whatHappened: u.what_happened, stillSafe: u.still_safe, whatToDo: u.what_to_do })),
  };
}

/**
 * The check's progress event: `done` and `total` are BYTES hashed of all the bytes to read (a true percentage) and `found` carries the games finished
 * and the games to do. The shared job panel reads a byte count from `found.bytes` and `found.bytes_total`, so they are added here (everything else is kept).
 */
export function withCheckBytes(event: JobProgress): JobProgress {
  if (event.stage !== "check" || typeof event.done !== "number" || typeof event.total !== "number" || event.total <= 0) return event;
  return { ...event, found: { ...event.found, bytes: event.done, bytes_total: event.total } };
}
