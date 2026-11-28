// ./src/api/gameStream.test.ts
/** The staged games read, folded into rows: rows exist before names, a name only ever fills in, nothing is drawn twice, and the final list settles in the same order. */
import { describe, expect, it } from "vitest";
import { t } from "../i18n";
import { EMPTY_STREAM, foldGameEvent, settle, standInName, streamGames } from "./gameStream";
import type { Game, JobProgress } from "./types";

const ID_A = "0100000000001000";
const ID_B = "0100000000002000";
const listEvent = (ids: string[], extra: Partial<JobProgress> = {}): JobProgress => ({ stage: "read", message: "Reading the console's list", found: { games: ids.length, archived: 4 }, discovered: ids.map((id) => ({ id, label: id, kind: "game", data: { stage: "list", storage: "card" } })), ...extra });
const nameEvent = (id: string, name: string, done: number, total: number): JobProgress => ({ stage: "metadata", message: "Reading names and icons", done, total, discovered: [{ id, label: name, kind: "game", data: { stage: "names", name, publisher: "Made Up", display_version: "1.0.2", icon_path: `${id}.jpg` } }] });
const noIcon = () => undefined;

describe("folding the staged read", () => {
  it("draws every game from the console's list at once, with a stand-in name and the engine's counts", () => {
    const stream = foldGameEvent(EMPTY_STREAM, listEvent([ID_A, ID_B]));
    expect(stream.stage).toBe("list");
    expect([stream.games, stream.archived]).toEqual([2, 4]);
    const games = streamGames(stream, noIcon);
    expect(games.map((g) => g.id)).toEqual([ID_A, ID_B]);
    expect(games[0].name).toBe(standInName(ID_A));
    expect(games[0].name).toBe(t("games.standIn", { id: "1000" }));
    expect(games.every((g) => g.pending && g.partial && g.storage === "card" && !g.iconUrl)).toBe(true);
    expect(games[0].name).not.toMatch(/unnamed/i);
  });

  it("fills a name in as it is read, keeps the order, never duplicates and never goes back to a placeholder", () => {
    let stream = foldGameEvent(EMPTY_STREAM, listEvent([ID_A, ID_B]));
    stream = foldGameEvent(stream, nameEvent(ID_B, "Zebra Zoom", 1, 2));
    let games = streamGames(stream, (p) => `url:${p}`);
    expect(games.map((g) => g.id)).toEqual([ID_A, ID_B]);
    expect(games[1]).toMatchObject({ name: "Zebra Zoom", publisher: "Made Up", displayVersion: "1.0.2", iconUrl: `url:${ID_B}.jpg`, pending: false });
    expect(games[0].pending).toBe(true);
    expect([stream.done, stream.total, stream.stage]).toEqual([1, 2, "names"]);
    // The same name event twice, and a late repeat of the list, change nothing.
    stream = foldGameEvent(stream, nameEvent(ID_B, "Zebra Zoom", 1, 2));
    stream = foldGameEvent(stream, listEvent([ID_A, ID_B]));
    games = streamGames(stream, noIcon);
    expect(games).toHaveLength(2);
    expect(games[1].name).toBe("Zebra Zoom");
    expect(stream.stage).toBe("names");
    // A game that could not be named is settled all the same (its stand-in stays, the row stops waiting).
    stream = foldGameEvent(stream, { stage: "metadata", message: "", done: 2, total: 2, discovered: [{ id: ID_A, label: ID_A, kind: "game", data: { stage: "names" } }] });
    const last = streamGames(stream, noIcon)[0];
    expect([last.pending, last.name]).toEqual([false, standInName(ID_A)]);
  });

  it("follows the remembered-names stage with its own done and total, and ignores events of other reads", () => {
    let stream = foldGameEvent(EMPTY_STREAM, listEvent([ID_A]));
    stream = foldGameEvent(stream, { stage: "remembered", message: "x", done: 0, total: 45 });
    expect([stream.stage, stream.done, stream.total]).toEqual(["remembered", 0, 45]);
    const same = foldGameEvent(stream, { stage: "online", message: "not mine", done: 9, total: 9 });
    expect(same).toBe(stream);
  });

  it("settles against the final list: the same games, in the order they were first drawn, with any new ones after", () => {
    const stream = foldGameEvent(EMPTY_STREAM, listEvent([ID_B, ID_A]));
    const make = (id: string): Game => ({ id, name: id, publisher: "", displayVersion: "", sizeBytes: 1, storage: "card", parts: [], extraMissing: 0, problems: [] });
    const settled = settle(stream, [make(ID_A), make("0100000000003000"), make(ID_B)]);
    expect(settled.map((g) => g.id)).toEqual([ID_B, ID_A, "0100000000003000"]);
    expect(settled.every((g) => !g.pending && !g.partial)).toBe(true);
  });
});
