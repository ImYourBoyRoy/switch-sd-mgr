// ./src/views/games/gameFilters.test.ts
import { describe, expect, it } from "vitest";
import { buildGames } from "../../api/mockData";
import { formatBytes, percent, relativeTime } from "../../api/format";
import { filterCounts, filterGames, sortGames } from "./gameFilters";
import type { FilterId } from "./gameFilters";

const games = buildGames();
const none = new Set<string>();

describe("filterGames", () => {
  it("matches words in the name or publisher, ignoring case and accents", () => {
    const found = filterGames(games, "TURBO fox", new Set(), none);
    expect(found.length).toBeGreaterThan(0);
    expect(found.every((g) => g.publisher === "Turbo Fox")).toBe(true);
    expect(filterGames(games, "  ", new Set(), none)).toHaveLength(games.length);
    expect(filterGames(games, "nothing-like-this", new Set(), none)).toHaveLength(0);
  });

  it("combines filters with AND", () => {
    const filters = new Set<FilterId>(["card", "update"]);
    const result = filterGames(games, "", filters, none);
    expect(result.every((g) => g.update !== undefined && (g.storage === "card" || g.storage === "both"))).toBe(true);
  });

  it("filters favourites and problems", () => {
    const fav = new Set([games[3].id]);
    expect(filterGames(games, "", new Set<FilterId>(["favourite"]), fav).map((g) => g.id)).toEqual([games[3].id]);
    expect(filterGames(games, "", new Set<FilterId>(["problem"]), none)).toHaveLength(3);
  });
});

describe("sortGames", () => {
  it("sorts by name, size and recent, with favourites first", () => {
    expect(sortGames(games, "name", none)[0].name <= sortGames(games, "name", none)[1].name).toBe(true);
    const bySize = sortGames(games, "size", none);
    expect(bySize[0].sizeBytes).toBeGreaterThanOrEqual(bySize[1].sizeBytes);
    const fav = new Set([games[7].id]);
    expect(sortGames(games, "name", fav)[0].id).toBe(games[7].id);
    const recent = sortGames(games, "recent", none);
    expect((recent[0].lastPlayed ?? 0) >= (recent[1].lastPlayed ?? 0)).toBe(true);
  });

  it("does not change the input", () => {
    const copy = [...games];
    sortGames(games, "size", none);
    expect(games).toEqual(copy);
  });
});

describe("counts and formatting", () => {
  it("counts every filter", () => {
    const counts = filterCounts(games, none);
    expect(counts.console + counts.card).toBeGreaterThanOrEqual(games.length);
    expect(counts.problem).toBe(3);
  });

  it("formats sizes and times in plain words", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1_500_000_000)).toBe("1.50 GB");
    expect(formatBytes(62_500_000_000)).toBe("62.5 GB");
    expect(percent(1, 4)).toBe(25);
    expect(percent(5, 0)).toBe(0);
    expect(relativeTime(1000, 1000 + 86400 * 3)).toBe("3 days ago");
    expect(relativeTime(1000, 1000 + 86400)).toBe("yesterday");
  });
});
