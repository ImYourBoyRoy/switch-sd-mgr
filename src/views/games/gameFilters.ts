// ./src/views/games/gameFilters.ts
/** Pure search, filter and sort for the My Games screen (kept separate so it is unit tested). */
import type { Game } from "../../api/types";

export type FilterId = "console" | "card" | "update" | "extra" | "problem" | "favourite";
export type SortId = "name" | "size" | "recent";

export function matchesFilter(game: Game, filter: FilterId, favourites: ReadonlySet<string>): boolean {
  switch (filter) {
    case "console":
      return game.storage === "console" || game.storage === "both";
    case "card":
      return game.storage === "card" || game.storage === "both";
    case "update":
      return game.update !== undefined;
    case "extra":
      return game.extraMissing > 0 || game.parts.some((p) => p.kind === "extra");
    case "problem":
      return game.problems.length > 0;
    case "favourite":
      return favourites.has(game.id);
  }
}

export function normalize(text: string): string {
  return text.toLowerCase().normalize("NFKD").replace(/[̀-ͯ]/g, "");
}

/** Every active filter must match (AND), the query matches name or publisher word-wise. */
export function filterGames(games: Game[], query: string, filters: ReadonlySet<FilterId>, favourites: ReadonlySet<string>): Game[] {
  const words = normalize(query).split(/\s+/).filter(Boolean);
  return games.filter((game) => {
    for (const f of filters) if (!matchesFilter(game, f, favourites)) return false;
    if (words.length === 0) return true;
    const haystack = normalize(`${game.name} ${game.publisher}`);
    return words.every((w) => haystack.includes(w));
  });
}

export function sortGames(games: Game[], sort: SortId, favourites: ReadonlySet<string>): Game[] {
  const list = [...games];
  const byName = (a: Game, b: Game) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
  list.sort((a, b) => {
    const fav = Number(favourites.has(b.id)) - Number(favourites.has(a.id));
    if (fav !== 0) return fav;
    if (sort === "size") return b.sizeBytes - a.sizeBytes || byName(a, b);
    if (sort === "recent") return (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0) || byName(a, b);
    return byName(a, b);
  });
  return list;
}

export function filterCounts(games: Game[], favourites: ReadonlySet<string>): Record<FilterId, number> {
  const ids: FilterId[] = ["console", "card", "update", "extra", "problem", "favourite"];
  return Object.fromEntries(ids.map((id) => [id, games.filter((g) => matchesFilter(g, id, favourites)).length])) as Record<FilterId, number>;
}
