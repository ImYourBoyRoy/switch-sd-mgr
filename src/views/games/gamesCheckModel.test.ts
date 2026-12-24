// ./src/views/games/gamesCheckModel.test.ts
/** The plain logic of "Check my games": how big the check is, how a result is grouped and worded, and the small summary kept per card. No React here. */
import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import { mapGamesCheck, withCheckBytes } from "../../api/checkMap";
import { buildMockGamesCheck } from "../../api/mockGamesCheck";
import { buildArchivedGames, buildGames, buildGameWithExtras } from "../../api/mockData";
import type { Game, GameCheckGame, GamesCheck } from "../../api/types";
import { cardKeyOf, estimateCheck, gamesProgress, groupChecked, nameOf, problemLine, rememberable, rememberedLine, sizeSentences, summaryOf, threeParts } from "./gamesCheckModel";

const GB = 1_000_000_000;
const game = (over: Partial<Game> & { id: string }): Game => ({ name: over.id, publisher: "", displayVersion: "1.0.0", sizeBytes: GB, storage: "card", parts: [], extraMissing: 0, problems: [], ...over });
const checked = (over: Partial<GameCheckGame> & { applicationId: string; status: GameCheckGame["status"] }): GameCheckGame => ({ name: over.applicationId, version: "1.0.0", storage: "card", filesChecked: 1, filesTotal: 1, bytesChecked: GB, problems: [], whatHappened: null, stillSafe: null, whatToDo: null, ...over });
const check = (games: GameCheckGame[], over: Partial<GamesCheck> = {}): GamesCheck => {
  const count = (s: GameCheckGame["status"]) => games.filter((g) => g.status === s).length;
  return {
    card: "SWITCHTEST",
    checkedAt: "2026-12-20T10:00:00.000Z",
    scope: "all",
    overall: games.some((g) => ["damaged", "incomplete", "unreadable"].includes(g.status)) ? "problem" : "good",
    headline: "",
    games,
    totals: { games: games.length, good: count("good"), damaged: count("damaged"), incomplete: count("incomplete"), unreadable: count("unreadable"), archived: count("archived"), notChecked: count("not_checked"), files: 0, bytes: 0 },
    unchecked: [],
    ...over,
  };
};

describe("how big the check is", () => {
  it("counts installed games only, at about one minute for every 5 GB, never less than a minute", () => {
    const games = [game({ id: "a", sizeBytes: 12 * GB }), game({ id: "b", sizeBytes: 13 * GB }), game({ id: "c", archived: true, sizeBytes: 0 }), game({ id: "d", partial: true, sizeBytes: 50 * GB })];
    expect(estimateCheck(games)).toEqual({ games: 2, bytes: 25 * GB, minutes: 5 });
    expect(estimateCheck([game({ id: "a", sizeBytes: 1 })]).minutes).toBe(1);
    expect(estimateCheck(games, ["a"])).toEqual({ games: 1, bytes: 12 * GB, minutes: 3 });
  });

  it("says 'a few minutes' when no size is known, and never invents one", () => {
    const unknown = estimateCheck([game({ id: "a", sizeBytes: 0 })]);
    expect(unknown).toEqual({ games: 1, bytes: 0, minutes: null });
    expect(sizeSentences(unknown)).toEqual([t("gcheck.before.count", { count: 1 }), t("gcheck.before.time.unknown")]);
    expect(sizeSentences(estimateCheck([]))).toEqual([t("gcheck.before.time.unknown")]);
  });

  it("writes the size and the time as two plain sentences, with the singular where it is one", () => {
    expect(sizeSentences(estimateCheck([game({ id: "a", sizeBytes: 62 * GB }), game({ id: "b", sizeBytes: 3 * GB })]))).toEqual(["2 games, about 65.0 GB.", "It takes about 13 minutes."]);
    expect(sizeSentences(estimateCheck([game({ id: "a", sizeBytes: 4 * GB })]))).toEqual(["1 game, about 4.00 GB.", "It takes about 1 minute."]);
  });
});

describe("grouping and wording the result", () => {
  const games = [checked({ applicationId: "g1", status: "good" }), checked({ applicationId: "g2", status: "unreadable" }), checked({ applicationId: "g3", status: "damaged" }), checked({ applicationId: "g4", status: "archived" }), checked({ applicationId: "g5", status: "incomplete" }), checked({ applicationId: "g6", status: "good" })];

  it("puts the games that need a look first, the most worrying first, and the good ones, archived and unchecked apart", () => {
    const groups = groupChecked(check([...games, checked({ applicationId: "g7", status: "not_checked" })]));
    expect(groups.attention.map((g) => g.applicationId)).toEqual(["g3", "g5", "g2"]);
    expect(groups.good.map((g) => g.applicationId)).toEqual(["g1", "g6"]);
    expect(groups.archived).toHaveLength(1);
    expect(groups.notChecked).toHaveLength(1);
  });

  it("says all good with the count, and names one game when one game was asked about", () => {
    const good = check([checked({ applicationId: "a", status: "good" }), checked({ applicationId: "b", status: "good" }), checked({ applicationId: "c", status: "archived" })]);
    expect(summaryOf(good)).toMatchObject({ mood: "current", title: "All 2 games are good." });
    const one = check([checked({ applicationId: "a", name: "Garden Friends", status: "good" })], { scope: "some" });
    expect(summaryOf(one).title).toBe("Garden Friends is good.");
  });

  it("says which kind of trouble, and that the other games are fine only when some are", () => {
    const damaged = check([checked({ applicationId: "a", status: "damaged" }), checked({ applicationId: "b", status: "damaged" }), checked({ applicationId: "c", status: "good" })]);
    expect(summaryOf(damaged)).toMatchObject({ mood: "danger", title: "2 games have damaged files. Your other games are fine." });
    expect(summaryOf(check([checked({ applicationId: "a", status: "damaged" })])).title).toBe("1 game has damaged files.");
    expect(summaryOf(check([checked({ applicationId: "a", status: "incomplete" }), checked({ applicationId: "b", status: "good" })]))).toMatchObject({ mood: "attention", title: "1 game is missing files. Your other games are fine." });
    expect(summaryOf(check([checked({ applicationId: "a", status: "unreadable" })])).title).toBe("1 game could not be read.");
    expect(summaryOf(check([checked({ applicationId: "a", status: "unreadable" }), checked({ applicationId: "b", status: "damaged" })])).title).toBe("2 games need a look.");
  });

  it("never calls a check that looked at nothing good", () => {
    const none = check([checked({ applicationId: "a", status: "not_checked" })], { overall: "not_checked", headline: "The card could not be read" });
    expect(summaryOf(none)).toMatchObject({ mood: "attention", title: "The card could not be read" });
    expect(summaryOf(check([])).mood).toBe("attention");
  });

  it("writes a file that did not match quietly: what it is, the end of its id, what is wrong, how big", () => {
    expect(problemLine({ contentId: "0100aaaa0000b003", kind: "add_on", what: "does_not_match", bytes: 120_000_000 })).toBe("An extra (…b003) does not match what it should be, 120 MB");
    expect(problemLine({ contentId: "0100aaaa00000800", kind: "update", what: "missing", bytes: null })).toBe("The update (…0800) is missing");
  });

  it("uses the engine's three parts as written and the app's own sentences when it sent none; no jargon either way", () => {
    const said = threeParts(checked({ applicationId: "a", status: "damaged", whatHappened: "W", stillSafe: "S", whatToDo: "N" }));
    expect(said).toEqual({ what: "W", safe: "S", next: "N" });
    const own = threeParts(checked({ applicationId: "a", name: "Pony Valley", status: "incomplete" }));
    expect(own.what).toContain("Pony Valley");
    for (const text of [...Object.values(own), ...Object.values(threeParts(checked({ applicationId: "a", status: "unreadable" }))), summaryOf(check([checked({ applicationId: "a", status: "damaged" })])).body]) expect(text).not.toMatch(/hash|NCA|SHA|sha256/i);
  });

  it("names a game the engine could not name by the end of its id", () => {
    expect(nameOf({ name: null, applicationId: "0100aaaa00000000" })).toBe("Game …0000");
    expect(nameOf({ name: " ", applicationId: "0100aaaa00000000" })).toBe("Game …0000");
  });
});

describe("what is remembered per card", () => {
  const NOW = Date.parse("2026-12-23T10:00:00.000Z") / 1000;

  it("keeps a few lines: when, the verdict, the totals and the games with a problem (never the whole result)", () => {
    const result = check([checked({ applicationId: "a", name: "A", status: "damaged" }), checked({ applicationId: "b", status: "good" })]);
    const kept = rememberable(result);
    expect(kept).toEqual({ checkedAt: result.checkedAt, overall: "problem", totals: result.totals, problemGames: [{ applicationId: "a", name: "A", status: "damaged" }] });
    expect(JSON.stringify(kept).length).toBeLessThan(600);
  });

  it("does not keep a check of one game (it says nothing about the card) or one that looked at nothing", () => {
    expect(rememberable(check([checked({ applicationId: "a", status: "good" })], { scope: "some" }))).toBeNull();
    expect(rememberable(check([], { overall: "not_checked" }))).toBeNull();
  });

  it("says it in one quiet line: all good, or how many had trouble; and nothing at all for a card never checked", () => {
    const good = rememberable(check([checked({ applicationId: "a", status: "good" })]));
    expect(rememberedLine(good, NOW)?.text).toBe("Games checked 3 days ago: all good");
    expect(rememberedLine(good, NOW)?.tone).toBe("good");
    const bad = rememberable(check([checked({ applicationId: "a", status: "damaged" }), checked({ applicationId: "b", status: "incomplete" })]));
    expect(rememberedLine(bad, NOW)).toEqual({ tone: "attention", text: "Games checked 3 days ago: 2 games had damaged or missing files" });
    expect(rememberedLine(rememberable(check([checked({ applicationId: "a", status: "damaged" })])), NOW)?.text).toBe("Games checked 3 days ago: 1 game had damaged or missing files");
    expect(rememberedLine(undefined, NOW)).toBeNull();
    expect(rememberedLine({ checkedAt: "?", overall: "not_checked", totals: check([]).totals, problemGames: [] }, NOW)).toBeNull();
  });

  it("keys a card by its name whichever way it is asked", () => {
    expect(cardKeyOf("card:SWITCHTEST")).toBe(cardKeyOf("switchtest"));
  });
});

describe("the engine's answer and its progress", () => {
  it("maps the contract, treating a word it does not know as the careful one", () => {
    const mapped = mapGamesCheck({
      card: "SWITCHTEST",
      checked_at: "2026-12-23T10:00:00Z",
      scope: "all",
      overall: "problem",
      headline: "h",
      games: [{ application_id: "0100", name: null, version: "1.0", status: "mystery", storage: "console storage", problems: [{ content_id: "ab", kind: "odd", what: "strange", bytes: null }] }],
      totals: { games: 1, good: 0 },
      unchecked: [{ code: "x", title: "T", what_happened: "w", still_safe: "s", what_to_do: "d" }],
    });
    expect(mapped.games[0]).toMatchObject({ applicationId: "0100", name: null, status: "not_checked", storage: "console", problems: [{ contentId: "ab", kind: "other", what: "unreadable", bytes: null }] });
    expect(mapped.unchecked[0]).toMatchObject({ code: "x", whatHappened: "w" });
    expect(mapped.totals.good).toBe(0);
  });

  it("turns the check's bytes into the numbers the shared job panel reads, and leaves other events alone", () => {
    const event = { stage: "check", message: "Checking Pony Valley", done: 5, total: 20, found: { games_done: 1, games_total: 3 } };
    expect(withCheckBytes(event).found).toEqual({ games_done: 1, games_total: 3, bytes: 5, bytes_total: 20 });
    const other = { stage: "read", message: "x", done: 1, total: 2 };
    expect(withCheckBytes(other)).toBe(other);
    expect(gamesProgress(event)).toEqual({ done: 1, total: 3 });
    expect(gamesProgress({ stage: "check", message: "" })).toBeNull();
  });

  it("builds a mock card with one damaged add-on and one game missing a file, and an all-good one on request", () => {
    const games = [...buildGames().slice(0, 12), buildGameWithExtras(), ...buildArchivedGames()];
    const mixed = buildMockGamesCheck("SWITCHTEST", games, "mixed");
    expect(mixed.totals).toMatchObject({ damaged: 1, incomplete: 1 });
    expect(mixed.games.find((g) => g.status === "damaged")?.problems[0]).toMatchObject({ kind: "add_on", what: "does_not_match" });
    expect(mixed.overall).toBe("problem");
    const good = buildMockGamesCheck("SWITCHTEST", games, "good");
    expect(good.overall).toBe("good");
    expect(good.totals.damaged + good.totals.incomplete).toBe(0);
    expect(buildMockGamesCheck("SWITCHTEST", games, "mixed", [games[0].id])).toMatchObject({ scope: "some" });
  });
});
