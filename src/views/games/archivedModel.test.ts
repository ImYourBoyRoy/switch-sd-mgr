// ./src/views/games/archivedModel.test.ts
/** The archived-games model: what the console remembers in words, what the game folders hold (every case), the plain sentences, the install groups and the counts. */
import { describe, expect, it } from "vitest";
import type { Game, LibraryCardState, LibraryFolders, LibraryGame } from "../../api/types";
import { buildArchivedGames } from "../../api/mockData";
import { blank, folderFacts, groupByStorage, matchOf, readyCount, rememberedOf, rememberedWords, splitInstallable, statusWords } from "./archivedModel";
import type { FolderFacts } from "./archivedModel";

const games = buildArchivedGames();
const [lantern, skyway, garden] = games;
const FACTS: FolderFacts = { folders: [{ id: "NAS-Games", label: "NAS-Games", path: "/nas", purpose: "games", enabled: true, priority: 1, state: "ready", reachable: true, lastScan: 5, counts: { files: 1, games: 1, updates: 0, extras: 0, damaged: 0 } }], scanned: true, offline: [] };

const card = (over: Partial<LibraryCardState> = {}): LibraryCardState => ({ onCard: false, extras: 0, newToCard: true, updateReady: false, extrasToAdd: 0, libraryMissingUpdate: false, extrasOnlyOnCard: 0, addTitleIds: [], addBytes: 0, ...over });
const rowOf = (game: Game, over: Partial<LibraryGame> = {}): LibraryGame => ({ id: game.id, label: game.name, nameSource: "control", publisher: "", base: { version: 0 }, extras: { have: 0, known: 0 }, sizeBytes: 1, folders: ["NAS-Games"], files: 1, tags: [], group: "A", ...over });
const ids = (game: Game) => game.parts.map((p) => p.titleId);

describe("what the console remembers", () => {
  it("is said in plain words, with the update's release and the add-on count", () => {
    expect(rememberedWords(lantern)).toBe("the game");
    expect(rememberedWords(skyway)).toBe("the game, an update (Release 3) and 2 add-ons");
    expect(rememberedOf(games[4]).storage).toBe("console");
    expect(rememberedOf(skyway).extras).toHaveLength(2);
  });
});

describe("the status of one archived game against the game folders", () => {
  it("is complete when the folders bring the game, the update and every add-on, with the folder named and the size", () => {
    const m = matchOf(skyway, rowOf(skyway, { update: { version: 3 * 65536 }, extras: { have: 2, known: 2 }, card: card({ addTitleIds: ids(skyway), addBytes: 7_400_000_000 }) }), FACTS);
    expect(m.kind).toBe("complete");
    expect(m.installable).toBe(true);
    const words = statusWords(m);
    expect(words.line).toBe("In your game folders: the game, its update and 2 add-ons (7.40 GB)");
    expect(words.note).toBe("Found in NAS-Games.");
    expect(words.tone).toBe("good");
  });

  it("is partial when only some add-ons are there, and says what is not", () => {
    const here = ids(garden).slice(0, 3);
    const m = matchOf(garden, rowOf(garden, { update: { version: 2 * 65536 }, card: card({ addTitleIds: here, addBytes: 5 }) }), FACTS);
    expect(m.kind).toBe("partial");
    expect(m.installable).toBe(true);
    expect(statusWords(m).line).toContain("the game, its update and 1 of 3 add-ons");
    expect(statusWords(m).note).toContain("Not there: 2 add-ons.");
  });

  it("names an older update in the folders", () => {
    const cafe = games[3];
    const m = matchOf(cafe, rowOf(cafe, { update: { version: 65536 }, card: card({ addTitleIds: ids(cafe) }) }), FACTS);
    expect(m.kind).toBe("partial");
    expect(statusWords(m).line).toContain("an older update (Release 1)");
  });

  it("is parts-only when the folders hold an update but not the game, and damaged when the file is damaged; neither can be installed", () => {
    const parts = matchOf(lantern, rowOf(lantern, { base: undefined, update: { version: 65536 }, card: card({ newToCard: false, cantAdd: "no_game" }) }), FACTS);
    expect(parts.kind).toBe("parts_only");
    expect(parts.installable).toBe(false);
    expect(statusWords(parts).line).toContain("only have an update");
    const damaged = matchOf(lantern, rowOf(lantern, { card: card({ cantAdd: "damaged" }) }), FACTS);
    expect(damaged.kind).toBe("damaged");
    expect(damaged.installable).toBe(false);
  });

  it("is missing when no folder holds it, and 'may be there' only when a folder cannot be reached", () => {
    const missing = matchOf(lantern, undefined, FACTS);
    expect(missing.kind).toBe("missing");
    expect(statusWords(missing).line).toBe("Not in your game folders");
    expect(statusWords(missing).note).toBeUndefined();
    const down = matchOf(lantern, undefined, { ...FACTS, offline: ["USB drive"] });
    expect(statusWords(down).note).toContain("USB drive");
  });

  it("uses only what the folders really say: not looked through, no folders, a holder that cannot be reached, a cut-short list", () => {
    expect(matchOf(lantern, undefined, { ...FACTS, scanned: false }).kind).toBe("not_scanned");
    expect(statusWords(blank("not_scanned")).action).toBe("look");
    expect(matchOf(lantern, undefined, { folders: [], scanned: false, offline: [] }).kind).toBe("no_folders");
    expect(statusWords(blank("no_folders")).action).toBe("open_folders");
    const unreachable = matchOf(skyway, rowOf(skyway, { folders: ["USB drive"] }), { ...FACTS, offline: ["USB drive"] });
    expect(unreachable.kind).toBe("unreachable");
    expect(unreachable.installable).toBe(false);
    expect(statusWords(unreachable).line).toBe("Your game folder ‘USB drive’ cannot be reached right now");
    // A list cut short must never claim a game is not in the folders.
    expect(matchOf(lantern, undefined, FACTS, true).kind).toBe("unknown");
  });

  it("reads the folders' own state: only games folders that are switched on count, and one that was ever looked through is scanned", () => {
    const folders = { folders: [
      { id: "A", label: "A", path: "/a", purpose: "games", enabled: true, priority: 1, state: "not_scanned", reachable: true, lastScan: null, counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } },
      { id: "B", label: "B", path: "/b", purpose: "firmware", enabled: true, priority: 2, state: "ready", reachable: true, lastScan: 9, counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } },
      { id: "C", label: "C", path: "/c", purpose: "games", enabled: false, priority: 3, state: "unreachable", reachable: false, lastScan: 9, counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } },
    ], packages: 0, lastScan: null } as LibraryFolders;
    const facts = folderFacts(folders);
    expect(facts.folders.map((f) => f.label)).toEqual(["A"]);
    expect(facts.scanned).toBe(false);
    expect(facts.offline).toEqual([]);
  });
});

describe("choosing several", () => {
  it("counts the games the folders can bring and how many stay as they are", () => {
    const matches = new Map([[skyway.id, matchOf(skyway, rowOf(skyway, { update: { version: 3 * 65536 }, card: card({ addTitleIds: ids(skyway) }) }), FACTS)], [lantern.id, matchOf(lantern, undefined, FACTS)]]);
    expect(splitInstallable([skyway, lantern], matches)).toEqual({ ready: [skyway], left: 1 });
    expect(readyCount([skyway, lantern], matches)).toBe(1);
  });

  it("groups by the storage the console entry lives in, the memory card first", () => {
    const groups = groupByStorage([games[4], skyway, garden]);
    expect(groups.map((g) => [g.storage, g.games.map((x) => x.name)])).toEqual([["card", ["Skyway Racers 2", "Garden Friends Deluxe"]], ["console", ["Dino Dig Junior"]]]);
    expect(groupByStorage([skyway]).map((g) => g.storage)).toEqual(["card"]);
  });
});
