// ./src/api/mockGamesCheck.ts
/**
 * "Check my games" for the mock engine: what the engine's `cmd_games_check` would answer for a made-up card (every installed game read, one add-on that does not
 * match, one game missing a file, the rest good; or all good for a test that asks for it) and the progress it would stream (bytes read of all bytes, the game being
 * read, games finished of games to do). All names and numbers are made up; the sentences are the engine's style of three plain parts.
 */
import type { Game, GameCheckGame, GameCheckProblem, GamesCheck, JobProgress } from "./types";

export type MockCheckOutcome = "mixed" | "good";

const present = (g: Game) => g.parts.filter((p) => !p.archived);

/** The games a check looks at: every installed game (or just the asked ones); archived games have no files, so they are listed as archived. */
function inScope(games: Game[], only?: string[]): Game[] {
  return only && only.length > 0 ? games.filter((g) => only.includes(g.id)) : games;
}

function gameResult(g: Game, kind: "good" | "damaged" | "incomplete"): GameCheckGame {
  const parts = present(g);
  const base = { applicationId: g.id, name: g.name, version: g.displayVersion || null, storage: g.storage, filesTotal: parts.length };
  if (g.archived) return { ...base, status: "archived", filesTotal: 0, filesChecked: 0, bytesChecked: 0, problems: [], whatHappened: null, stillSafe: null, whatToDo: null };
  if (kind === "damaged") {
    const extra = parts.find((p) => p.kind === "extra") ?? parts[parts.length - 1];
    const problems: GameCheckProblem[] = [{ contentId: extra.titleId, kind: extra.kind === "extra" ? "add_on" : extra.kind === "update" ? "update" : "base", what: "does_not_match", bytes: extra.sizeBytes }];
    return {
      ...base,
      status: "damaged",
      filesChecked: parts.length,
      bytesChecked: g.sizeBytes,
      problems,
      whatHappened: `One extra of ${g.name} does not match what it should be, so it may not work.`,
      stillSafe: "Your saved progress and the rest of the game are fine. Nothing was changed.",
      whatToDo: "Add the game again from your game files. Your saved progress is kept.",
    };
  }
  if (kind === "incomplete") {
    const part = parts.find((p) => p.kind === "update") ?? parts[0];
    return {
      ...base,
      status: "incomplete",
      filesChecked: Math.max(0, parts.length - 1),
      bytesChecked: Math.max(0, g.sizeBytes - part.sizeBytes),
      problems: [{ contentId: part.titleId, kind: part.kind === "update" ? "update" : "base", what: "missing", bytes: null }],
      whatHappened: `A file of ${g.name} is missing from the card, so the game may not start.`,
      stillSafe: "Your saved progress is kept, and nothing was changed.",
      whatToDo: "Add the game again from your game files, or remove it if you no longer play it.",
    };
  }
  return { ...base, status: "good", filesChecked: parts.length, bytesChecked: g.sizeBytes, problems: [], whatHappened: null, stillSafe: null, whatToDo: null };
}

/** Which games the mixed card has trouble with: the first game with an extra has a damaged extra, and the third installed game with none is missing a file. */
function troubled(games: Game[]): { damaged: string | null; incomplete: string | null } {
  const installed = games.filter((g) => !g.archived && present(g).length > 0);
  const damaged = installed.find((g) => present(g).some((p) => p.kind === "extra")) ?? null;
  const incomplete = installed.filter((g) => g !== damaged && !present(g).some((p) => p.kind === "extra"))[2] ?? null;
  return { damaged: damaged?.id ?? null, incomplete: incomplete?.id ?? null };
}

export function buildMockGamesCheck(cardLabel: string, games: Game[], outcome: MockCheckOutcome, only?: string[], now = new Date()): GamesCheck {
  const bad = outcome === "mixed" ? troubled(games) : { damaged: null, incomplete: null };
  const results = inScope(games, only).map((g) => gameResult(g, g.id === bad.damaged ? "damaged" : g.id === bad.incomplete ? "incomplete" : "good"));
  const count = (status: GameCheckGame["status"]) => results.filter((r) => r.status === status).length;
  const problem = count("damaged") + count("incomplete") + count("unreadable") > 0;
  return {
    card: cardLabel,
    checkedAt: now.toISOString(),
    scope: only && only.length > 0 ? "some" : "all",
    overall: problem ? "problem" : "good",
    headline: problem ? "Some game files are not as they should be" : "Every game file is as it should be",
    games: results,
    totals: {
      games: results.length,
      good: count("good"),
      damaged: count("damaged"),
      incomplete: count("incomplete"),
      unreadable: count("unreadable"),
      archived: count("archived"),
      notChecked: count("not_checked"),
      files: results.reduce((n, r) => n + r.filesChecked, 0),
      bytes: results.reduce((n, r) => n + r.bytesChecked, 0),
    },
    unchecked: [],
  };
}

/**
 * The events of one check: `slices` per game, each a little further in bytes, the message naming the game, and the running count of games finished. Absolute numbers,
 * like the engine's.
 */
export function mockCheckEvents(check: GamesCheck, slices: number): JobProgress[] {
  const todo = check.games.filter((g) => g.status !== "archived");
  const total = Math.max(1, todo.reduce((n, g) => n + Math.max(g.bytesChecked, 1), 0));
  const events: JobProgress[] = [];
  let done = 0;
  todo.forEach((g, index) => {
    const size = Math.max(g.bytesChecked, 1);
    for (let s = 1; s <= slices; s += 1) {
      const at = done + Math.round((size * s) / slices);
      events.push({ stage: "check", message: `Checking ${g.name ?? "a game"}`, done: Math.min(at, total), total, found: { games_done: s === slices ? index + 1 : index, games_total: todo.length } });
    }
    done += size;
  });
  return events;
}
